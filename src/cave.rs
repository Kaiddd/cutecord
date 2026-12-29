//! Small icons that Discord draws itself, next to names in its lists.
//!
//! Discord builds a row from boxes: it makes the name, then the line the name is in, then puts that line
//! into the row. A few instructions of ours watch those three steps (`name` runs in place of making the
//! name, `push` before anything is put into a box) and, right before the line is done, put icons into it
//! with Discord's own function for icons. So they scroll, clip, fade and resize like everything else.
//! Which icons somebody has is in a table in Discord's memory that cutecord fills.
//!
//! Typing dots at the end of a channel's row work alike: `row` runs in place of making a row and sees whose it
//! is, `end_of_row` in place of finishing it.
//!
//! Each of the two is there completely or not at all: if any part isn't found exactly as expected, it's left out.
use crate::{
    plugins::channels::compact,
    scan::{Patch, Pe},
    shapes::{self, Shapes},
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::{collections::HashMap, ffi::c_void};

const WHAT: &str = "icons next to names";
/// The code is the first pages, what it reads and writes comes after.
const CODE: usize = 0x4000;
const TABLE: usize = CODE + 0x2000;
/// The channels where somebody is typing: how many, then their ids.
const TYPING: usize = CODE + 0x100;
const MOST: usize = 239;
/// For each of them, which text says who (`Table::people`), and what to show.
const PEOPLE: usize = CODE + 0xb00;
pub const TYPING_DOTS: u16 = 0x1000;
pub const TYPING_AVATARS: u16 = 0x2000;
const ROWS: usize = 1 << 14;
/// An id, up to 13 icons, an end, when they came to a voice channel (in seconds), and which text is about them.
const ROW: usize = 128;
/// Where the texts are that show up when an icon is pointed at: for each a place from here (0: none), where there's
/// its length and then itself. Texts are never changed, but new ones written, first into one half and then the other,
/// so that Discord never reads one that's half written.
const SLOTS: usize = TABLE + ROWS * ROW;
const TEXTS: usize = 1 << 12;
const HALF: usize = 1 << 19;
pub const LEN: usize = SLOTS + TEXTS * 4 + HALF * 2;
/// The first texts: those of the platforms' icons, in the order of `shapes::PLATFORMS`, and that of a hidden channel.
const FIXED: [&str; 6] = ["Desktop", "Web", "Mobile", "Embedded (Console or Game)", "VR", "Hidden Channel"];
/// The thread message of a click on somebody's voice channel (0), avatar (1) or banner (2) on their profile, with who. For those two
/// there's what kind of profile it is above that: a popout, the whole one (1), or that in a direct message.
pub const CLICK: u32 = 0x8000 + 63;

/// Where an icon is shown.
pub const MEMBERS: u8 = 1;
/// Instead of a channel's own.
pub const CHANNEL: u8 = 2;
/// At the end of a channel's row.
pub const END: u8 = 4;
/// Not a place: the channel looks muted.
pub const MUTED: u8 = 8;
/// Next to who wrote a message.
pub const MESSAGES: u8 = 16;
/// Next to whom a direct message is with.
pub const DMS: u8 = 32;
/// Next to the name on somebody's profile.
pub const PROFILE: u8 = 64;
/// On a server's tooltip.
pub const SERVER: u8 = 128;
/// Where somebody's badges start on their profile. The same as the one before: servers have rows of their own.
pub const BADGES: u8 = SERVER;
/// Whose icons are yours, for the popout over your panel, which doesn't say who you are.
pub const OWN: u64 = 1;
/// The colour of the text around the icon.
pub const PLAIN: u32 = u32::MAX;

/// One of Discord's icons, its size in pixels, and its colour (0xrrggbb).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Icon {
    pub name: &'static str,
    pub places: u8,
    pub size: u8,
    pub color: u32,
}
/// The lowest byte of an icon's colour in the table says what it shows when it's pointed at: the text of a platform
/// (from 1), that the channel is hidden, with the mouse as something that does nothing, or that of the row (`VOICE`),
/// which goes to the voice channel when it's clicked. 0xff is nothing.
const HIDDEN: u32 = 6;
const VOICE: u32 = 7;
/// Not an icon at all: a click on this channel opens it like a text channel, instead of joining it or listing its posts.
const CLOSED: u32 = 8;
/// Not one either: nothing but the name is in the header of this channel, and it has no list of members. The one before has that too.
const BARE: u32 = 9;
pub const OPENS_PAGE: Icon = Icon { name: "Lock", places: 0, size: 0, color: 0 };
pub const BARE_PAGE: Icon = Icon { name: "Lock", places: 0, size: 0, color: 1 };

// The data page: +0 push (its first bytes, then on to the rest), +10 id, +18 the name's box, +20 the line it's in, +28 where this is.
// Discord's functions, with the address for the result first: +30 new typing dots(name, length, colour), +38 dots to child(dots, source),
// +48 new box(source), +50 flex(box), +58 items-center(box), +60 pixels(u8), +68 gap(box, pixels), +70 add child(box, child), +78 box to child(box, source).
// +40 where the dots' size is, +80 where the end of a list item is, +88 what this row gets, +90 their colour, +a0 a source location,
// +c0 a name, +d0 the table's row of the channel being made, +d8 where a channel's id is in what its row is made from, +e0 its icon, +e8 whether it's muted,
// +f0 icon to child(icon, source), +100 the channels with dots.
// For the rows of text channels: +910 new typing dots(key, colour, size, opacity) -> box, +918 add box(box, box) -> box. For all channels: +920 the one whose row is made if somebody is typing, +928 its entry in
// +b00, for each channel with dots the text about them and what to show.
// For messages: +930 where the message is in what the line after the name is made from, +938 where its author is, +940 their id,
// +958 where what a direct message's row is made from is in its function,
// For profiles, each taking a box and returning it: +960 new box, +968 flex, +970 items-center, +978 may shrink, +980 gap(box, pixels);
// +988 where the user's id is in what a profile's name is made from.
// +948 where the last reason to make that line is, +950 where the author is from the message's start.
// For icons that show a text: +990 id(result, box, id), +998 tooltip(result, box, text), +9a0 click(result, box, handler),
// +9a8 text(result, start, length), +9b0 box with an id to child(result, box), +9b8 style(box), +9c0 where the pointer's
// look is in there, +9c8 where the box is in what tooltip makes, +9d0 child that draws itself(what) -> its address,
// +9d8 before getting memory(), +9e0 memory(size, alignment), +9e8 where the address of PostThreadMessageW is,
// +9f0 the thread to tell, +9f8 a number for the line being made, +a00 what a handler can do, +a30 what a child that
// draws itself can do, +a68 new box of the other kind(), +a70 drops the rest of what tooltip makes.
// For avatars: +a80 new avatar(result, Arc of its address), +a88 where its size is in there, +a90 avatar to child(result, avatar),
// +a98 drop an Arc(where it is), +aa0 text with a style(result, start, length), +aa8 add text(result, box, text), +ab0 style of
// text(result, box, which), +ab8 colour of text(result, box, colour), +8b8 digits of the same width(result, box) (0: not known).
// For tooltips with more than a text: +8c0 which text says what's in the next one (0: only a text), +8c8 where a tooltip has that (0: can't be),
// +8d0 what that can do.
// For servers' tooltips: +ac0 column(result, box), +ac8 what a server's has below the name (its first bytes, then on to the rest),
// +ad0 where the server's id is in what that is made from.
// For the card of somebody in a voice channel, whose function has +ad8 the user's id and +ae0 where it's drawn from rbp:
// +ae8 how many seconds ago something was, with news about it every second(where, id, milliseconds, paused, window, app),
// +af0 one more than how long the one whose card is made has been there, +af8 whether times have letters.
// For avatars that overlap: +d00 stacked avatars to child(result, what they are, source), +d08 picture(result, text with its address,
// size as a float), +d10 what a handler can do that only keeps a click from what's behind.
// For embeds of profiles: +d40 where the user's id is from rbp. For small profiles: +e88 where it is in what they're made from.
// For pictures on profiles that can be clicked: +d48 what their handler can do, +d78 where the user's id is in what a profile is made from,
// +d80 which kind of profile it is, +d88 the banner, +d90 whether there's a profile for the server (2: no), +d98 that one's banner (-1: none),
// and in a box's style +da0 whether it's placed freely, +da8 how far from the top, +db0 from the left, +db8 its width, and then its height;
// +dc0 whether ViewIcons is on.
// For the voice panel: +dc8 since when you're in the channel there (0: no timer), in seconds, +dd0 scope(window, app) -> its address (38h bytes).
// For colours like those of Discord's own buttons with icons: +de0 theme(app) -> what says where its colours are, +de8 where the colour of icons
// is in there, +df0 the one when they're pointed at, +df8 where a style has the text's colour, +e00 colour for a style(result, rgba),
// +e08 new style(result), +e10 where a box has the style for when it's pointed at, +e18 and for when its group is, +e20 what a box has(box).
// For mentions of channels, in a theme: +cf0 the text's colour, +cf8 the background.
// For the list of friends, in a style: +e28 whether it grows or shrinks, +e30 its size before that, +e38 round corners, +e40 the background, +e70 width and height;
// in a theme: +e48 a button's background, +e50 the one when its row is pointed at; from rbp in the row's function: +e58 the user's id, +e60 the app.
// +e68 makes room for one more in a list(list).
// For the rows of text channels, too: +1100 whether there's a button to invite somebody, and right after that one to edit it (0: not known).
// For dates of friend requests: +1000 the text's colour in a theme, +1008 its style.
// For clicks on voice channels that can't be joined: +e78 where a channel's kind is, +e80 a channel that looks like one for text;
// +dd8 where the row says from rbp that there's no button to open the chat.
// For joining a voice channel: +fe0 the one to join when it's opened next, +fe8 joins or opens(workspace, channel, context). With the highest bit
// it's a call in a direct message: +8 joins that(anything, channel, window, context).
// What's open: +900 the channel of the header that was made last, 1 for the list of friends, +8a8 (one byte) whether that's in the favorites.
// For profiles: +ff8 whose is to be opened when Discord goes somewhere next, +908 opens(workspace, user, whether there's a server, which, window, context).
// For the small ones: +890 whether that's the one to open, +894 what it's next to (x, y, width, height), +888 the server it's for, +880 opens(workspace, user,
// whether there's a server, which, whether there's a channel, which, what it's next to, x, y, window, context).
// For messages to somebody: with 2 in +890 it's not their profile but the conversation, which +8b0 opens(workspace, user, context).
std::arch::global_asm!(
    r#"
.globl cute_cave
.globl cute_cave_end
.globl cute_cave_draw
.globl cute_cave_click
.globl cute_cave_home
.globl cute_cave_favorites
.globl cute_cave_reactors
.globl cute_cave_inside
.globl cute_cave_who
.globl cute_cave_open_picture
.globl cute_cave_view
.globl cute_cave_gone
.globl cute_cave_server
.globl cute_cave_members
.globl cute_cave_member
.globl cute_cave_height
.p2align 4
cute_cave:
.set D, cute_cave + 0x4000
.set T, cute_cave + 0x206000

// Calls r11 with the caller's arguments, of which up to four are on the stack; keeps rcx in rbx.
.macro forward
    push rbx
    sub rsp, 0x50
    mov rbx, rcx
    mov rax, [rsp + 0x80]
    mov [rsp + 0x20], rax
    mov rax, [rsp + 0x88]
    mov [rsp + 0x28], rax
    mov rax, [rsp + 0x90]
    mov [rsp + 0x30], rax
    mov rax, [rsp + 0x98]
    mov [rsp + 0x38], rax
    call r11
.endm
.macro back
    add rsp, 0x50
    pop rbx
    ret
.endm

// Makes the name with the function in r11, and keeps the id in rcx, the resulting box, and r10, where this is.
cute_cave_name:
    mov [rip + D + 0x28], r10
    mov qword ptr [rip + D + 0x18], 0
    forward
    mov [rip + D + 0x10], rbx
    mov [rip + D + 0x18], rax
    mov qword ptr [rip + D + 0x20], 0
    back

// Before the child at rdx goes into the box at rcx.
cute_cave_push:
    cmp qword ptr [rip + D + 0x18], 0
    jne 2f
1:  jmp [rip + D]
2:  cmp dword ptr [rdx], 0
    jne 1b
    mov rax, [rdx + 8]
    cmp rax, [rip + D + 0x18]
    jne 3f
    mov [rip + D + 0x20], rcx
    jmp 1b
3:  add rax, 0x10
    cmp rax, [rip + D + 0x20]
    jne 1b
    // The line is done.
    mov qword ptr [rip + D + 0x18], 0
    mov r10, [rip + D + 0x10]
    call cute_cave_find
    test r10, r10
    jz 1b
    push rcx
    push rdx
    sub rsp, 0x28
    mov rcx, [rip + D + 0x20]
    mov rdx, r10
    mov r8d, [rip + D + 0x28]
    call cute_cave_icons
    add rsp, 0x28
    pop rdx
    pop rcx
    jmp 1b

// The table's row for the id in r10, or 0. Changes only rax.
cute_cave_find:
    push r8
    push r9
    push r11
    mov r8, r10
    xor r10d, r10d
    test r8, r8
    jz 3f
    movabs r9, 0x9E3779B97F4A7C15
    imul r9, r8
    shr r9, 50
    mov r11d, 32
1:  mov r10, r9
    shl r10, 7
    lea rax, [rip + D + 0x2000]
    add r10, rax
    cmp [r10], r8
    je 3f
    cmp qword ptr [r10], 0
    je 2f
    inc r9
    and r9d, 0x3fff
    dec r11d
    jnz 1b
2:  xor r10d, r10d
3:  pop r11
    pop r9
    pop r8
    ret

// The colour of the icon at rbx for Discord in ecx, 0 for that of the text around it, and in ax whether it has its own.
.macro color
    mov ecx, [rbx + 4]
    lea eax, [rcx - 6]
    cmp al, 1
    ja 7f
    xor ecx, ecx
7:  test ecx, ecx
    jz 7f
    mov cl, 0xff
7:  mov eax, 0x100
    test ecx, ecx
    mov edx, 1
    cmovz eax, edx
.endm

// Puts the icons in the table's row at rdx that belong into the place in r8 into the box at rcx.
cute_cave_icons:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x60
    mov r12, rcx
    mov edi, r8d
    mov r13, rdx
    lea rbx, [rdx + 8]
    mov esi, 15
1:  cmp word ptr [rbx], 0
    jz 3f
    test [rbx + 2], dil
    jz 2f
    movzx eax, byte ptr [rbx + 4]
    dec eax
    cmp eax, 7
    jae 5f
    cmp qword ptr [rip + D + 0x9d0], 0
    jne 6f
5:  // A child of the kind "icon": size in pixels, colour, number, and whether it has its own colour.
    mov cl, [rbx + 3]
    call [rip + D + 0x60]
    xorps xmm1, xmm1
    movups [rsp + 0x20], xmm1
    movups [rsp + 0x30], xmm1
    mov dword ptr [rsp + 0x20], 2
    mov dword ptr [rsp + 0x24], 6
    movss [rsp + 0x28], xmm0
    color
    mov [rsp + 0x2c], ecx
    mov [rsp + 0x3e], ax
    mov ax, [rbx]
    mov [rsp + 0x3c], ax
    mov rcx, r12
    lea rdx, [rsp + 0x20]
    call [rip + D]
2:  add rbx, 8
    dec esi
    jnz 1b
3:  add rsp, 0x60
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret
6:  // One that shows something when it's pointed at.
    mov rcx, [r13]
    mov rdx, rbx
    mov r9d, edi
    lea r8, [rsp + 0x40]
    mov eax, [r13 + 124]
    call cute_cave_what
    mov rcx, r12
    lea rdx, [rsp + 0x40]
    call cute_cave_node
    test eax, eax
    jz 5b
    jmp 2b

// Puts a child of the kind that says itself what's drawn into the box at rcx, with the notes at rdx for `cute_cave_draw`,
// in memory that Discord frees. Returns 0 without memory.
cute_cave_node:
    push rbx
    push rsi
    push rdi
    sub rsp, 0x1b0
    mov rsi, rcx
    mov rdi, rdx
    call [rip + D + 0x9d8]
    mov ecx, 0x30
    mov edx, 8
    call [rip + D + 0x9e0]
    test rax, rax
    jz 1f
    mov rbx, rax
    mov qword ptr [rbx], 1
    mov qword ptr [rbx + 8], 2 // one more than there is, see `cute_cave_gone`
    movups xmm0, [rdi]
    movups [rbx + 0x10], xmm0
    movups xmm0, [rdi + 0x10]
    movups [rbx + 0x20], xmm0
    xorps xmm1, xmm1
    lea rax, [rsp + 0x40]
    lea rcx, [rsp + 0x1b0]
7:  movups [rax], xmm1
    add rax, 16
    cmp rax, rcx
    jne 7b
    mov qword ptr [rsp + 0x40], 2
    mov qword ptr [rsp + 0x68], 0x11
    mov [rsp + 0x70], rbx
    lea rax, [rip + D + 0xa30]
    mov [rsp + 0x78], rax
    mov byte ptr [rsp + 0x168], 0x18
    lea rax, [rip + D + 0xc0]
    mov [rsp + 0x170], rax
    mov rax, [rip + D + 0xa8]
    mov [rsp + 0x178], rax
    mov byte ptr [rsp + 0x180], 0xff
    mov qword ptr [rsp + 0x198], 8
    lea rcx, [rsp + 0x40]
    call [rip + D + 0x9d0]
    xorps xmm1, xmm1
    movups [rsp + 0x20], xmm1
    movups [rsp + 0x30], xmm1
    mov dword ptr [rsp + 0x20], 10
    mov [rsp + 0x28], rax
    mov rcx, rsi
    lea rdx, [rsp + 0x20]
    call [rip + D]
    mov eax, 1
1:  add rsp, 0x1b0
    pop rdi
    pop rsi
    pop rbx
    ret

// Notes at r8 what `cute_cave_tip` needs: the icon at rdx, whose it is (rcx), the text about them (eax), and a number
// that no other icon has, from rcx or r10 and the place in r9. Changes only rax, rcx and r9.
cute_cave_what:
    mov r10, rcx
cute_cave_what_of:
    mov [r8 + 8], rcx
    mov [r8 + 16], rax
    mov rcx, [rdx]
    mov [r8], rcx
    shl rcx, 48
    shl r9, 40
    xor rcx, r9
    xor rcx, r10
    mov [r8 + 24], rcx
    ret

// Draws an icon that isn't Discord's to draw: rcx is for the result, rdx what `cute_cave_what` noted. Without an icon it's who is typing, and with -1 how long somebody has been in voice.
cute_cave_draw:
    push rbx
    sub rsp, 0x20
    mov rbx, rcx
    lea rax, [rip + cute_cave_tip]
    lea r10, [rip + cute_cave_people]
    cmp word ptr [rdx], 0
    cmovz rax, r10
    lea r10, [rip + cute_cave_timer]
    cmp word ptr [rdx], -1
    cmovz rax, r10
    lea r10, [rip + cute_cave_cover]
    cmp word ptr [rdx], -2
    cmovz rax, r10
    lea r10, [rip + cute_cave_elapsed]
    cmp word ptr [rdx], -3
    cmovz rax, r10
    lea r10, [rip + cute_cave_counted]
    cmp word ptr [rdx], -4
    cmovz rax, r10
    // The app; the window is in r9.
    mov r8, [rsp + 0x50]
    call rax
    mov byte ptr [rbx + 0x20], 0
    mov rax, rbx
    add rsp, 0x20
    pop rbx
    ret
// The same for those who only want to know what's in it: nothing.
cute_cave_tree:
    jmp [rip + D + 0xa68]
cute_cave_nothing:
    ret
// The notes are about to be freed. Until here they say somebody else may still look at them, because Discord keeps the ones
// of children that only it has for the next child of the same type, and there's no such type of ours.
cute_cave_gone:
    mov qword ptr [rcx - 8], 1
    ret
// A click on an icon, on Discord's thread for its window; whose it is, is at rcx.
cute_cave_click:
    mov r8, [rcx]
    xor r9d, r9d
// Tells the thread that listens r8 and r9.
cute_cave_tell:
    sub rsp, 0x28
    mov ecx, [rip + D + 0x9f0]
    test ecx, ecx
    jz 1f
    mov edx, 0x803f
    mov rax, [rip + D + 0x9e8]
    call [rax]
1:  add rsp, 0x28
    ret

// The same for somebody's avatar (1) or banner (2) on their profile, with the profile's kind above that.
cute_cave_view:
    mov r8, [rcx]
    mov r9, [rcx + 8]
    jmp cute_cave_tell

// Makes a box that covers the one it's in, and tells about clicks on it, as a child at rcx. At rdx there's -2 (as 16 bits, then how far from the left and how wide if not all of it), the user's id, what `cute_cave_view` tells, and a number for the id.
cute_cave_cover:
    push rbx
    push rsi
    push r12
    sub rsp, 0x1f0
    mov rbx, rcx
    mov rsi, rdx
    lea rcx, [rsp + 0x40]
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    lea r12, [rsp + 0xd0]
    mov rcx, r12
    lea rdx, [rsp + 0x40]
    mov r8, [rsi + 24]
    call cute_cave_id
    mov rcx, r12
    call [rip + D + 0x9b8]
    mov rcx, [rip + D + 0x9c0]
    mov byte ptr [rax + rcx], 5
    mov rcx, [rip + D + 0xda0]
    mov byte ptr [rax + rcx], 1
    xor edx, edx
    mov rcx, [rip + D + 0xda8]
    mov [rax + rcx], rdx
    mov rcx, [rip + D + 0xdb0]
    mov [rax + rcx], rdx
    // All of it, as 1.0 (the number) of what it's in (2).
    mov rcx, [rip + D + 0xdb8]
    movabs rdx, 0x3f80000000000002
    mov [rax + rcx], rdx
    mov [rax + rcx + 8], rdx
    // Or a part of that: so many pixels from the left, and so wide.
    cmp word ptr [rsi + 4], 0
    je 2f
    mov [rsp + 0x38], rax
    mov cl, [rsi + 2]
    call [rip + D + 0x60]
    movd edx, xmm0
    shl rdx, 32
    mov rax, [rsp + 0x38]
    mov rcx, [rip + D + 0xdb0]
    mov [rax + rcx], rdx
    mov cl, [rsi + 4]
    call [rip + D + 0x60]
    movd edx, xmm0
    shl rdx, 32
    mov rax, [rsp + 0x38]
    mov rcx, [rip + D + 0xdb8]
    mov [rax + rcx], rdx
2:  call [rip + D + 0x9d8]
    mov ecx, 0x20
    mov edx, 8
    call [rip + D + 0x9e0]
    test rax, rax
    jz 1f
    mov qword ptr [rax], 1
    mov qword ptr [rax + 8], 1
    movups xmm0, [rsi + 8]
    movups [rax + 16], xmm0
    mov [rsp + 0x20], rax
    lea rax, [rip + D + 0xd48]
    mov [rsp + 0x28], rax
    mov qword ptr [rsp + 0x30], 0
    lea rcx, [rsp + 0x160]
    mov rdx, r12
    lea r8, [rsp + 0x20]
    call [rip + D + 0x9a0]
    lea r12, [rsp + 0x160]
1:  mov rcx, rbx
    mov rdx, r12
    call [rip + D + 0x9b0]
    add rsp, 0x1f0
    pop r12
    pop rsi
    pop rbx
    ret

// Makes the icon at rdx as a child at rcx: no id, then the same as in `cute_cave_icons`.
cute_cave_icon:
    push rbx
    push rsi
    sub rsp, 0x68
    mov rbx, rdx
    mov rsi, rcx
    mov cl, [rbx + 3]
    call [rip + D + 0x60]
    xorps xmm1, xmm1
    movups [rsp + 0x20], xmm1
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm1
    movups [rsp + 0x50], xmm1
    mov qword ptr [rsp + 0x20], 2
    mov dword ptr [rsp + 0x40], 6
    movss [rsp + 0x44], xmm0
    color
    mov [rsp + 0x48], ecx
    mov [rsp + 0x5a], ax
    mov ax, [rbx]
    mov [rsp + 0x58], ax
    mov rcx, rsi
    lea rdx, [rsp + 0x20]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0xf0]
    add rsp, 0x68
    pop rsi
    pop rbx
    ret

// Gives the box at rdx an id with the number r8, and puts that at rcx.
cute_cave_id:
    sub rsp, 0x58
    mov byte ptr [rsp + 0x20], 5
    mov [rsp + 0x28], r8
    mov byte ptr [rsp + 0x30], 0x18
    lea rax, [rip + D + 0xc0]
    mov [rsp + 0x38], rax
    mov rax, [rip + D + 0xa8]
    mov [rsp + 0x40], rax
    lea r8, [rsp + 0x20]
    call [rip + D + 0x990]
    add rsp, 0x58
    ret

// Lets the box at r12, which has an id, show the text at rdx, r8 long, when it's pointed at.
cute_cave_says:
    sub rsp, 0x118
    lea rcx, [rsp + 0x20]
    call [rip + D + 0x9a8]
    lea rcx, [rsp + 0x40]
    mov rdx, r12
    lea r8, [rsp + 0x20]
    mov eax, 0x41300000
    movd xmm3, eax
    call [rip + D + 0x998]
    // Before the box there's what the text was made from.
    mov rcx, [rip + D + 0x9c8]
    lea rcx, [rsp + rcx + 0x40]
    xor eax, eax
4:  movups xmm0, [rcx + rax]
    movups [r12 + rax], xmm0
    add eax, 16
    cmp eax, 0x80
    jne 4b
    mov rcx, [rcx + rax]
    mov [r12 + rax], rcx
    lea rcx, [rsp + 0x40]
    call [rip + D + 0xa70]
    add rsp, 0x118
    ret

// In place of what makes a tooltip (rcx: for the result, rdx: the box, r8: what it is; r11: that function): the same, and with
// more than a text if `cute_cave_tip` noted that.
cute_cave_inside:
    cmp qword ptr [rip + D + 0x8c0], 0
    je 1f
    push rcx
    push rdx
    push r8
    push r11
    sub rsp, 0x28
    call [rip + D + 0x9d8]
    mov ecx, 0x18
    mov edx, 8
    call [rip + D + 0x9e0]
    xor ecx, ecx
    xchg rcx, [rip + D + 0x8c0]
    add rsp, 0x28
    pop r11
    pop r8
    test rax, rax
    jz 2f
    mov qword ptr [rax], 1
    mov qword ptr [rax + 8], 1
    mov [rax + 16], rcx
    mov rcx, [rip + D + 0x8c8]
    mov [r8 + rcx], rax
    lea rax, [rip + D + 0x8d0]
    mov [r8 + rcx + 8], rax
2:  pop rdx
    pop rcx
1:  jmp r11

// What's in the tooltip about a voice channel, in place of its text (rcx: for the result, whose first 8 bytes are 0 for only the text;
// rdx: where there's which text; r9: the app). That has, each after its length: the text for a tooltip without all this, what kind of channel it
// is, its name, its icon if it's to look like a mention (0: one without), an icon like in the table, how many more there are than avatars, and the addresses of those.
cute_cave_who:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    push r14
    push r15
    sub rsp, 0x2a0
    mov rbx, rcx
    mov r14, [rdx]
    mov r13, r9
    mov qword ptr [rcx], 0
    lea rsi, [rip + T]
    mov eax, r14d
    mov eax, [rsi + rax * 4]
    test eax, eax
    jz 9f
    add rsi, rax
    mov eax, [rsi]
    lea rdi, [rsi + rax + 4]
    mov eax, [rsi + 4]
    lea rsi, [rsi + rax + 8]
    lea rcx, [rsp + 0x40]
    mov dl, 6
    call cute_cave_column
    mov r15d, 2
1:  mov r8d, [rsi]
    lea rdx, [rsi + 4]
    lea rsi, [rdx + r8]
    test r8d, r8d
    jz 2f
    cmp r15d, 1
    jne 3f
    cmp dword ptr [rsi], 0
    je 3f
    lea rcx, [rsp + 0x40]
    call cute_cave_mention
    jmp 2f
    // "body-sm/semibold", in the tooltip's own colour.
3:
    lea rcx, [rsp + 0x160]
    mov r9d, 17
    xor eax, eax
    call cute_cave_text
    lea rcx, [rsp + 0x40]
    lea rdx, [rsp + 0x160]
    call cute_cave_into
2:  dec r15d
    jnz 1b
    mov eax, [rsi]
    lea rsi, [rsi + rax + 4]
    lea rcx, [rsp + 0xd0]
    mov dl, 6
    call cute_cave_line
    mov eax, [rsi]
    lea r15, [rsi + 4]
    lea rsi, [r15 + rax]
    test eax, eax
    jz 3f
    // The icon is in a box of its own, for its colour.
    lea rcx, [rsp + 0x160]
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    lea rcx, [rsp + 0x1f0]
    lea rdx, [rsp + 0x160]
    call [rip + D + 0x50]
    lea rcx, [rsp + 0x20]
    mov rdx, r15
    call cute_cave_icon
    lea rcx, [rsp + 0x1f0]
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x70]
    lea r12, [rsp + 0x160]
    mov rcx, r12
    lea rdx, [rsp + 0x1f0]
    mov r8, r14
    bts r8, 60
    call cute_cave_id
    cmp qword ptr [rip + D + 0xde0], 0
    je 1f
    mov rcx, r13
    mov edx, 1
    call cute_cave_colours
1:  lea rcx, [rsp + 0x20]
    mov rdx, r12
    call [rip + D + 0x9b0]
    lea rcx, [rsp + 0xd0]
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x70]
3:  mov r15, rsi
    mov eax, [rsi]
    lea rdx, [rsi + rax + 4]
    mov r8, rdi
    lea rcx, [rsp + 0xd0]
    mov r9, r14
    bts r9, 61
    call cute_cave_stack
    mov r8d, [r15]
    test r8d, r8d
    jz 4f
    lea rcx, [rsp + 0x160]
    lea rdx, [r15 + 4]
    mov r9d, 13
    xor eax, eax
    call cute_cave_text
    lea rcx, [rsp + 0xd0]
    lea rdx, [rsp + 0x160]
    call cute_cave_into
4:  lea rcx, [rsp + 0x40]
    lea rdx, [rsp + 0xd0]
    call cute_cave_into
    mov rcx, rbx
    lea rdx, [rsp + 0x40]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
9:  mov rax, rbx
    add rsp, 0x2a0
    pop r15
    pop r14
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Puts a channel into the box at rcx as Discord shows mentions: its name, r8 long, is at rdx and its icon after that and its length.
// The app is in r13, and the text's number in r14.
cute_cave_mention:
    push rbx
    push rsi
    push rdi
    push r12
    push r15
    sub rsp, 0x1f0
    mov rbx, rcx
    mov rsi, rdx
    mov edi, r8d
    // The icon and the name, 4 pixels apart.
    lea r15, [rsp + 0x40]
    mov rcx, r15
    mov dl, 4
    call cute_cave_line
    lea rdx, [rsi + rdi + 4]
    cmp qword ptr [rdx], 0
    je 1f
    lea rcx, [rsp + 0x20]
    call cute_cave_icon
    mov rcx, r15
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x70]
1:  lea r12, [rsp + 0xd0]
    mov rcx, r12
    mov rdx, rsi
    mov r8d, edi
    // "body-sm/medium"
    mov r9d, 16
    xor eax, eax
    call cute_cave_text
    mov rcx, r15
    mov rdx, r12
    call cute_cave_into
    // 2 pixels more at each side: the space between that and nothing.
    lea rdi, [rsp + 0x160]
    mov rcx, rdi
    mov dl, 2
    call cute_cave_line
    mov rcx, rdi
    call cute_cave_space
    mov rcx, rdi
    mov rdx, r15
    call cute_cave_into
    mov rcx, rdi
    call cute_cave_space
    mov rcx, r12
    mov rdx, rdi
    mov r8, r14
    bts r8, 59
    call cute_cave_id
    mov rcx, r13
    call cute_cave_theme
    mov rsi, rax
    mov rcx, r12
    call [rip + D + 0x9b8]
    mov rdi, rax
    mov rcx, rax
    mov rax, [rip + D + 0xcf0]
    mov edx, [rsi + rax]
    call cute_cave_text_colour
    mov rcx, rdi
    mov rax, [rip + D + 0xcf8]
    mov edx, [rsi + rax]
    call cute_cave_background
    // Corners of 3 pixels.
    add rdi, [rip + D + 0xe38]
    movabs rax, 0x4040000000000000
    mov ecx, 4
    rep stosq
    // In a line of its own, so that it's only as wide as it has to be.
    mov rcx, r15
    xor edx, edx
    call cute_cave_line
    lea rcx, [rsp + 0x20]
    mov rdx, r12
    call [rip + D + 0x9b0]
    mov rcx, r15
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x70]
    mov rcx, rbx
    mov rdx, r15
    call cute_cave_into
    add rsp, 0x1f0
    pop r15
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Makes an icon that shows its text when it's pointed at, as a child at rcx, from what `cute_cave_what` noted at rdx.
// Somebody's voice channel can be clicked, too, and has colours with the app in r8. 0 is none.
cute_cave_tip:
    push rbx
    push rsi
    push rdi
    push r12
    sub rsp, 0x238
    mov [rsp + 0x228], r8
    mov rbx, rcx
    mov rsi, rdx
    movzx edi, byte ptr [rdx + 4]
    lea rcx, [rsp + 0x60]
    call cute_cave_icon
    // A box around it, with an id.
    lea rcx, [rsp + 0x80]
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    lea rcx, [rsp + 0x110]
    lea rdx, [rsp + 0x80]
    call [rip + D + 0x50]
    lea rcx, [rsp + 0x110]
    lea rdx, [rsp + 0x60]
    call [rip + D + 0x70]
    lea r12, [rsp + 0x80]
    mov rcx, r12
    lea rdx, [rsp + 0x110]
    mov r8, [rsi + 24]
    call cute_cave_id
    cmp edi, 7
    jne 1f
    cmp qword ptr [rip + D + 0xde0], 0
    je 1f
    mov rcx, [rsp + 0x228]
    test rcx, rcx
    jz 1f
    movzx edx, byte ptr [rsi + 2]
    call cute_cave_colours
    // The text: how long it is, and then the text itself.
1:
    mov eax, edi
    cmp edi, 7
    jne 1f
    mov eax, [rsi + 16]
1:  and eax, 0xfff
    lea rdx, [rip + T]
    mov eax, [rdx + rax * 4]
    test eax, eax
    jz 2f
    add rdx, rax
    cmp edi, 7
    jne 1f
    // The first of several things.
    add rdx, 4
    cmp qword ptr [rip + D + 0x8c8], 0
    je 1f
    mov eax, [rsi + 16]
    and eax, 0xfff
    mov [rip + D + 0x8c0], rax
1:  mov r8d, [rdx]
    add rdx, 4
    call cute_cave_says
2:  cmp edi, 6
    jb 3f
    mov rcx, r12
    call [rip + D + 0x9b8]
    mov rcx, [rip + D + 0x9c0]
    // "OperationNotAllowed" and "PointingHand" in the list of the mouse's looks.
    mov byte ptr [rax + rcx], 17
    cmp edi, 6
    je 3f
    mov byte ptr [rax + rcx], 5
    call [rip + D + 0x9d8]
    mov ecx, 0x18
    mov edx, 8
    call [rip + D + 0x9e0]
    test rax, rax
    jz 3f
    mov qword ptr [rax], 1
    mov qword ptr [rax + 8], 1
    mov rcx, [rsi + 8]
    mov [rax + 16], rcx
    mov [rsp + 0x30], rax
    lea rax, [rip + D + 0xa00]
    mov [rsp + 0x38], rax
    mov qword ptr [rsp + 0x40], 0
    lea rcx, [rsp + 0x1a0]
    mov rdx, r12
    lea r8, [rsp + 0x30]
    call [rip + D + 0x9a0]
    lea r12, [rsp + 0x1a0]
3:  mov rcx, rbx
    mov rdx, r12
    call [rip + D + 0x9b0]
    add rsp, 0x238
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Where the colours are of the app in rcx.
cute_cave_theme:
    sub rsp, 0x28
    // A theme is somewhere by itself (0), or shared in one of two ways, which it comes behind.
    call [rip + D + 0xde0]
    mov ecx, [rax + 0x10]
    mov rax, [rax + 0x18]
    test ecx, ecx
    jz 1f
    add rax, 0x10
    cmp ecx, 1
    jne 1f
    add rax, 0x60
1:  add rsp, 0x28
    ret

// Gives the box at r12, which has an id, the colours of Discord's icons that can be clicked, for the app in rcx. With 0 in edx it also
// looks like the buttons in the list of friends.
cute_cave_colours:
    push rbx
    push rsi
    push rdi
    push r13
    sub rsp, 0x2c8
    mov edi, edx
    call cute_cave_theme
    mov rbx, rax
    mov rcx, r12
    call [rip + D + 0x9b8]
    mov rsi, rax
    mov rax, [rip + D + 0xde8]
    mov edx, [rbx + rax]
    mov rcx, rsi
    call cute_cave_text_colour
    mov rcx, r12
    call [rip + D + 0xe20]
    mov r13, rax
    // Pointed at:
    lea rcx, [rsp + 0x40]
    call [rip + D + 0xe08]
    mov rax, [rip + D + 0xdf0]
    mov edx, [rbx + rax]
    lea rcx, [rsp + 0x40]
    call cute_cave_text_colour
    lea rdx, [rsp + 0x40]
    call cute_cave_kept
    mov rcx, [rip + D + 0xe10]
    mov [r13 + rcx], rax
    test edi, edi
    jnz 3f
    // 36 pixels (0 says it's that) each way, with what's in it in the middle (4), and never less.
    movabs rcx, 0x4210000000000000
    mov rax, [rip + D + 0xe70]
    mov [rsi + rax], rcx
    mov [rsi + rax + 8], rcx
    mov rax, [rip + D + 0x9c0]
    mov byte ptr [rsi + rax - 4], 4
    mov byte ptr [rsi + rax - 1], 4
    mov rax, [rip + D + 0xe28]
    mov ecx, 1
    mov [rsi + rax], rcx
    mov [rsi + rax + 8], rcx
    mov rax, [rip + D + 0xe30]
    mov ecx, -1
    mov [rsi + rax], rcx
    // As round as it gets: 9999 pixels.
    mov rax, [rip + D + 0xe38]
    movabs rcx, 0x461c3c0000000000
    mov [rsi + rax], rcx
    mov [rsi + rax + 8], rcx
    mov [rsi + rax + 16], rcx
    mov [rsi + rax + 24], rcx
    mov rax, [rip + D + 0xe48]
    mov edx, [rbx + rax]
    mov rcx, rsi
    call cute_cave_background
    // Its row is pointed at: the group's name, and the style.
    lea rcx, [rsp + 0x40]
    call [rip + D + 0xe08]
    mov rax, [rip + D + 0xe50]
    mov edx, [rbx + rax]
    lea rcx, [rsp + 0x40]
    call cute_cave_background
    lea rdx, [rsp + 0x40]
    call cute_cave_kept
    test rax, rax
    jz 3f
    mov [rsp + 0x38], rax
    lea rcx, [rsp + 0x20]
    lea rdx, [rip + 9f]
    mov r8d, 10
    call [rip + D + 0x9a8]
    add r13, [rip + D + 0xe18]
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups [r13], xmm0
    movups [r13 + 0x10], xmm1
3:  add rsp, 0x2c8
    pop r13
    pop rdi
    pop rsi
    pop rbx
    ret
9:  .ascii "friend-row"

// Gives text and icons in the style at rcx the colour edx.
cute_cave_text_colour:
    push rbx
    sub rsp, 0x30
    mov rbx, rcx
    lea rcx, [rsp + 0x20]
    call [rip + D + 0xe00]
    add rbx, [rip + D + 0xdf8]
    mov dword ptr [rbx], 1
    movups xmm0, [rsp + 0x20]
    movups [rbx + 4], xmm0
    add rsp, 0x30
    pop rbx
    ret

// Gives the style at rcx the background edx.
cute_cave_background:
    push rbx
    sub rsp, 0x30
    mov rbx, rcx
    lea rcx, [rsp + 0x20]
    call [rip + D + 0xe00]
    add rbx, [rip + D + 0xe40]
    mov qword ptr [rbx], 0
    movups xmm0, [rsp + 0x20]
    movups [rbx + 8], xmm0
    xorps xmm0, xmm0
    movups [rbx + 0x18], xmm0
    movups [rbx + 0x28], xmm0
    movups [rbx + 0x38], xmm0
    add rsp, 0x30
    pop rbx
    ret

// Puts the style at rdx into memory of its own, which is returned, or 0 without any.
cute_cave_kept:
    push rsi
    push rdi
    sub rsp, 0x28
    mov rsi, rdx
    call [rip + D + 0x9d8]
    mov ecx, 0x280
    mov edx, 8
    call [rip + D + 0x9e0]
    test rax, rax
    jz 1f
    mov rdi, rax
    mov ecx, 0x50
    rep movsq
1:  add rsp, 0x28
    pop rdi
    pop rsi
    ret

// Puts the child at rdx into the list at rcx, before all others.
cute_cave_first:
    push rsi
    push rdi
    sub rsp, 0x28
    mov rdi, rcx
    mov rsi, rdx
    mov rax, [rdi + 16]
    cmp rax, [rdi]
    jne 1f
    call [rip + D + 0xe68]
1:  mov rax, [rdi + 16]
    inc qword ptr [rdi + 16]
    mov rcx, [rdi + 8]
    // They move by one: 32 bytes.
    shl rax, 5
    jz 3f
2:  movups xmm0, [rcx + rax - 0x20]
    movups xmm1, [rcx + rax - 0x10]
    movups [rcx + rax], xmm0
    movups [rcx + rax + 0x10], xmm1
    sub rax, 0x20
    jnz 2b
3:  movups xmm0, [rsi]
    movups xmm1, [rsi + 0x10]
    movups [rcx], xmm0
    movups [rcx + 0x10], xmm1
    add rsp, 0x28
    pop rdi
    pop rsi
    ret

// Makes a date as a child at rcx, for the app in r8. At rdx there's the date and what it says when it's pointed at, each after its length;
// r9 is a number that nothing else in the row has.
cute_cave_date:
    push rbx
    push rsi
    push rdi
    push r12
    sub rsp, 0x1d8
    mov rbx, rcx
    mov rsi, rdx
    mov rdi, r9
    mov rcx, r8
    call cute_cave_theme
    mov rcx, [rip + D + 0x1000]
    mov eax, [rax + rcx]
    lea rcx, [rsp + 0x140]
    lea rdx, [rsi + 4]
    mov r8d, [rsi]
    mov r9d, [rip + D + 0x1008]
    call cute_cave_text
    // A line has it in the middle: the buttons are as high as the row.
    lea rcx, [rsp + 0xb0]
    xor edx, edx
    call cute_cave_line
    lea rcx, [rsp + 0xb0]
    lea rdx, [rsp + 0x140]
    call cute_cave_into
    lea r12, [rsp + 0x20]
    mov rcx, r12
    lea rdx, [rsp + 0xb0]
    mov r8, rdi
    call cute_cave_id
    // Never narrower than the date.
    mov rcx, r12
    call [rip + D + 0x9b8]
    mov rcx, [rip + D + 0xe28]
    mov edx, 1
    mov [rax + rcx], rdx
    mov [rax + rcx + 8], rdx
    mov eax, [rsi]
    lea rdx, [rsi + rax + 8]
    mov r8d, [rsi + rax + 4]
    call cute_cave_says
    mov rcx, rbx
    mov rdx, r12
    call [rip + D + 0x9b0]
    add rsp, 0x1d8
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Puts the list of buttons at r8 into the box at rdx with the function in r11 (rcx: for the result), after somebody's voice icon and,
// before that, the date of their friend request.
// The row's function has who it is and the app.
cute_cave_friend:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x70
    mov rbx, rcx
    mov rsi, rdx
    mov rdi, r8
    mov r13, r11
    mov rax, [rip + D + 0xe58]
    mov r10, [rbp + rax]
    call cute_cave_find
    test r10, r10
    jz 5f
    // What's there for direct messages, if it's about voice (7).
    lea r12, [r10 + 8]
    mov ecx, 15
1:  cmp word ptr [r12], 0
    jz 5f
    test byte ptr [r12 + 2], 32
    jz 2f
    cmp byte ptr [r12 + 4], 7
    je 3f
2:  add r12, 8
    dec ecx
    jnz 1b
    jmp 5f
3:  mov rcx, [r10]
    mov eax, [r10 + 124]
    mov rdx, r12
    mov r9d, 33
    lea r8, [rsp + 0x50]
    call cute_cave_what
    // A button, whose icon has 20 pixels.
    mov word ptr [rsp + 0x52], 0x1400
    lea rcx, [rsp + 0x20]
    lea rdx, [rsp + 0x50]
    mov rax, [rip + D + 0xe60]
    mov r8, [rbp + rax]
    call cute_cave_tip
    mov rcx, rdi
    lea rdx, [rsp + 0x20]
    call cute_cave_first
    // Before that, when they or you sent a friend request: the table's row for that has bits of its own in the id.
5:  cmp qword ptr [rip + D + 0x1000], 0
    je 8f
    mov rax, [rip + D + 0xe58]
    mov r10, [rbp + rax]
    mov r12d, 3
    shl r12, 62
    or r12, r10
    mov r10, r12
    call cute_cave_find
    test r10, r10
    jz 8f
    mov eax, [r10 + 124]
    and eax, 0xfff
    lea rdx, [rip + T]
    mov eax, [rdx + rax * 4]
    test eax, eax
    jz 8f
    lea rdx, [rdx + rax + 4]
    lea rcx, [rsp + 0x20]
    mov rax, [rip + D + 0xe60]
    mov r8, [rbp + rax]
    mov r9, r12
    call cute_cave_date
    mov rcx, rdi
    lea rdx, [rsp + 0x20]
    call cute_cave_first
8:  mov rcx, rbx
    mov rdx, rsi
    mov r8, rdi
    call r13
    add rsp, 0x70
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Makes who is typing in a channel, as a child at rcx: avatars, how many more there are, and dots. At rdx there's 0, the channel,
// its entry in the list of texts and what to show, and a number for the id. Shows who they are when it's pointed at.
// The text is made by `Table::people`: how long all is; how long the names are, and those; the same for how many more
// there are, and for each avatar's address.
cute_cave_people:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x400
    mov rbx, rcx
    mov rsi, rdx
    lea rcx, [rsp + 0x40]
    mov dl, 6
    call cute_cave_line
    mov eax, [rsi + 16]
    and eax, 0xfff
    lea rdi, [rip + T]
    mov eax, [rdi + rax * 4]
    add rdi, rax
    test eax, eax
    cmovz rdi, rax
    jz 6f
    test dword ptr [rsi + 16], 0x2000
    jz 6f
    mov eax, [rdi + 4]
    lea r13, [rdi + rax + 8]
    mov eax, [r13]
    lea r12, [r13 + rax + 4]
    cmp qword ptr [rip + D + 0xd00], 0
    je 9f
    lea rcx, [rsp + 0x40]
    mov rdx, r12
    mov eax, [rdi]
    lea r8, [rdi + rax + 4]
    mov r9, [rsi + 24]
    call cute_cave_stack
    jmp 8f
    // Without Discord's own way, the avatars overlap by 4 pixels.
9:  lea rcx, [rsp + 0xd0]
    mov dl, -4
    call cute_cave_line
1:  mov eax, [rdi]
    lea rax, [rdi + rax + 4]
    cmp r12, rax
    jae 4f
    // The address as Discord keeps such texts: how many have it (we do), 1, and the text.
    call [rip + D + 0x9d8]
    mov ecx, [r12]
    add rcx, 0x17
    and rcx, -8
    mov edx, 8
    call [rip + D + 0x9e0]
    test rax, rax
    jz 4f
    mov ecx, [r12]
    lea rdx, [r12 + 4]
    lea r12, [rdx + rcx]
    mov [rsp + 0x2e0], rax
    mov [rsp + 0x2e8], rcx
    mov qword ptr [rax], 1
    mov qword ptr [rax + 8], 1
2:  dec rcx
    js 3f
    mov r8b, [rdx + rcx]
    mov [rax + rcx + 0x10], r8b
    jmp 2b
3:  lea rcx, [rsp + 0x160]
    lea rdx, [rsp + 0x2e0]
    call [rip + D + 0xa80]
    // The smallest size is 16 pixels.
    mov rax, [rip + D + 0xa88]
    mov byte ptr [rsp + rax + 0x160], 0
    mov rax, [rsp + 0x2e0]
    lock dec qword ptr [rax]
    jnz 5f
    lea rcx, [rsp + 0x2e0]
    call [rip + D + 0xa98]
5:  lea rcx, [rsp + 0x20]
    lea rdx, [rsp + 0x160]
    call [rip + D + 0xa90]
    lea rcx, [rsp + 0xd0]
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x70]
    jmp 1b
4:  lea rcx, [rsp + 0x40]
    lea rdx, [rsp + 0xd0]
    call cute_cave_into
    // How many more there are, in Discord's text style "body-xs/medium".
8:  cmp dword ptr [r13], 0
    je 6f
    lea rcx, [rsp + 0xd0]
    lea rdx, [r13 + 4]
    mov r8d, [r13]
    mov r9d, 13
    mov eax, 0xa6a6a6ff
    call cute_cave_text
    lea rcx, [rsp + 0x40]
    lea rdx, [rsp + 0xd0]
    call cute_cave_into
6:  test dword ptr [rsi + 16], 0x1000
    jz 7f
    lea rcx, [rsp + 0x40]
    call cute_cave_dots
7:  lea r12, [rsp + 0x2f0]
    mov rcx, r12
    lea rdx, [rsp + 0x40]
    mov r8, [rsi + 24]
    call cute_cave_id
    test rdi, rdi
    jz 8f
    lea rdx, [rdi + 8]
    mov r8d, [rdi + 4]
    call cute_cave_says
8:  mov rcx, rbx
    mov rdx, r12
    call [rip + D + 0x9b0]
    add rsp, 0x400
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret
// Puts avatars into the line at rcx that overlap like Discord's, each cut out where the next one is. Their addresses are
// from rdx to r8, each after its length, and r9 is a number for the id. A click on them doesn't reach the channel.
// What Discord has for that is 98h bytes: a list of a picture and a name each (20h and 18h bytes), .., -1, +28 an id, +50 nothing
// (ffh), +68 how many at most, +70 and +80 nothing, .., +97 the size (0 is 16 pixels).
cute_cave_stack:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    push r14
    sub rsp, 0x2e8
    mov rbx, rcx
    mov r12, rdx
    mov r14, r8
    mov r13, r9
    xor esi, esi
1:  cmp rdx, r14
    jae 2f
    mov eax, [rdx]
    lea rdx, [rdx + rax + 4]
    inc esi
    jmp 1b
2:  test esi, esi
    jz 7f
    call [rip + D + 0x9d8]
    imul ecx, esi, 0x38
    mov edx, 8
    call [rip + D + 0x9e0]
    test rax, rax
    jz 7f
    mov [rsp + 0x40], rsi
    mov [rsp + 0x48], rax
    mov qword ptr [rsp + 0x50], 0
3:  cmp r12, r14
    jae 6f
    // The address as Discord keeps such texts: how many have it (this one), 1, and the text.
    call [rip + D + 0x9d8]
    mov ecx, [r12]
    add rcx, 0x17
    and rcx, -8
    mov edx, 8
    call [rip + D + 0x9e0]
    test rax, rax
    jz 6f
    mov ecx, [r12]
    lea rdx, [r12 + 4]
    lea r12, [rdx + rcx]
    mov byte ptr [rsp + 0x20], 0x19
    mov [rsp + 0x28], rax
    mov [rsp + 0x30], rcx
    mov qword ptr [rax], 1
    mov qword ptr [rax + 8], 1
4:  dec rcx
    js 5f
    mov r8b, [rdx + rcx]
    mov [rax + rcx + 0x10], r8b
    jmp 4b
5:  mov cl, 16
    call [rip + D + 0x60]
    movaps xmm2, xmm0
    lea rcx, [rsp + 0xe0]
    lea rdx, [rsp + 0x20]
    // Only for addresses without "://" Discord would need the app here.
    xor r9d, r9d
    call [rip + D + 0xd08]
    imul rcx, [rsp + 0x50], 0x38
    add rcx, [rsp + 0x48]
    inc qword ptr [rsp + 0x50]
    movups xmm0, [rsp + 0xe0]
    movups [rcx], xmm0
    movups xmm0, [rsp + 0xf0]
    movups [rcx + 0x10], xmm0
    movups xmm0, [rsp + 0x20]
    movups [rcx + 0x20], xmm0
    mov rax, [rsp + 0x30]
    mov [rcx + 0x30], rax
    jmp 3b
6:  xor eax, eax
    mov [rsp + 0x58], rax
    mov dword ptr [rsp + 0x60], -1
    mov byte ptr [rsp + 0x68], 5
    mov [rsp + 0x70], r13
    mov byte ptr [rsp + 0x78], 0x18
    lea rcx, [rip + D + 0xc0]
    mov [rsp + 0x80], rcx
    mov rcx, [rip + D + 0xa8]
    mov [rsp + 0x88], rcx
    mov byte ptr [rsp + 0x90], 0xff
    mov [rsp + 0xa8], rsi
    mov [rsp + 0xb0], rax
    mov [rsp + 0xc0], rax
    mov [rsp + 0xd0], rax
    lea rcx, [rsp + 0xe0]
    lea rdx, [rsp + 0x40]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0xd00]
    // A box around them that takes the click.
    lea rcx, [rsp + 0x120]
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    lea rcx, [rsp + 0x1b0]
    lea rdx, [rsp + 0x120]
    call [rip + D + 0x50]
    lea rcx, [rsp + 0x1b0]
    lea rdx, [rsp + 0xe0]
    call [rip + D + 0x70]
    lea r12, [rsp + 0x120]
    mov rcx, r12
    lea rdx, [rsp + 0x1b0]
    mov r8, r13
    btc r8, 62
    call cute_cave_id
    call [rip + D + 0x9d8]
    mov ecx, 0x18
    mov edx, 8
    call [rip + D + 0x9e0]
    test rax, rax
    jz 8f
    mov qword ptr [rax], 1
    mov qword ptr [rax + 8], 1
    mov [rax + 16], r13
    mov [rsp + 0x100], rax
    lea rax, [rip + D + 0xd10]
    mov [rsp + 0x108], rax
    mov qword ptr [rsp + 0x110], 0
    lea rcx, [rsp + 0x240]
    mov rdx, r12
    lea r8, [rsp + 0x100]
    call [rip + D + 0x9a0]
    lea r12, [rsp + 0x240]
8:  lea rcx, [rsp + 0x20]
    mov rdx, r12
    call [rip + D + 0x9b0]
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x70]
7:  add rsp, 0x2e8
    pop r14
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret
// Puts the box at rdx into the one at rcx.
cute_cave_into:
    push rbx
    sub rsp, 0x40
    mov rbx, rcx
    lea rcx, [rsp + 0x20]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x70]
    add rsp, 0x40
    pop rbx
    ret
// Puts an empty box into the one at rcx, which leaves the space between two things there.
cute_cave_space:
    push rbx
    sub rsp, 0xb0
    mov rbx, rcx
    lea rcx, [rsp + 0x20]
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    call cute_cave_into
    add rsp, 0xb0
    pop rbx
    ret
// Makes a box at rcx for things below each other, dl pixels apart.
cute_cave_column:
    push rbx
    push rsi
    sub rsp, 0xb8
    mov rbx, rcx
    movzx esi, dl
    lea rcx, [rsp + 0x20]
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x50]
    lea rcx, [rsp + 0x20]
    mov rdx, rbx
    call [rip + D + 0xac0]
    mov ecx, esi
    call [rip + D + 0x60]
    movaps xmm2, xmm0
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x68]
    add rsp, 0xb8
    pop rsi
    pop rbx
    ret
// Makes a box at rcx with the text at rdx, r8 long, in Discord's text style r9 and the colour eax (0: that around it). With the
// highest bit of r9 all digits are as wide as each other.
cute_cave_text:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x130
    mov rbx, rcx
    mov rsi, rdx
    mov edi, r8d
    mov r12d, r9d
    mov r13d, eax
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    lea rcx, [rsp + 0x20]
    mov rdx, rbx
    call [rip + D + 0x50]
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    movzx r8d, r12w
    call [rip + D + 0xab0]
    lea rcx, [rsp + 0x20]
    mov rdx, rbx
    mov r8d, r13d
    test r13d, r13d
    jz 1f
    call [rip + D + 0xab8]
    jmp 3f
1:  mov eax, 0x88
2:  mov r8, [rdx + rax - 8]
    mov [rcx + rax - 8], r8
    sub eax, 8
    jnz 2b
3:  test r12d, r12d
    jns 3f
    btr r12d, 31
    cmp qword ptr [rip + D + 0x8b8], 0
    je 3f
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x8b8]
    lea rcx, [rsp + 0x20]
    mov rdx, rbx
    jmp 1b
3:  lea rcx, [rsp + 0xb0]
    mov rdx, rsi
    mov r8d, edi
    call [rip + D + 0xaa0]
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    lea r8, [rsp + 0xb0]
    call [rip + D + 0xaa8]
    add rsp, 0x130
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// In place of what makes the things below the name on a server's tooltip (rcx: for the result, whose first 8 bytes are 0 for nothing;
// rdx: what it's made from): the same, and below that how many are online and members. The table's row for the server, with
// a bit of its own in the id, has their icons, and the text both numbers (each after its length).
cute_cave_server:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x200
    mov rbx, rcx
    mov rax, [rip + D + 0xad0]
    mov rsi, [rdx + rax]
    mov [rip + D + 0xff0], rsi
    call [rip + D + 0xac8]
    mov r10, rsi
    bts r10, 62
    call cute_cave_find
    test r10, r10
    jz 5f
    cmp word ptr [r10 + 16], 0
    jz 5f
    mov eax, [r10 + 124]
    lea rdi, [rip + T]
    mov eax, [rdi + rax * 4]
    test eax, eax
    jz 5f
    lea rdi, [rdi + rax + 4]
    lea r12, [r10 + 8]
    lea rcx, [rsp + 0x40]
    mov dl, 12
    call cute_cave_line
    mov r13d, 2
2:  lea rcx, [rsp + 0xd0]
    mov dl, 7
    call cute_cave_line
    lea rcx, [rsp + 0x20]
    mov rdx, r12
    call cute_cave_icon
    lea rcx, [rsp + 0xd0]
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x70]
    lea rcx, [rsp + 0x160]
    lea rdx, [rdi + 4]
    mov r8d, [rdi]
    lea rdi, [rdx + r8]
    mov r9d, 16
    mov eax, 0x80848eff
    mov r10d, 0x23a55aff
    cmp r13d, 2
    cmove eax, r10d
    call cute_cave_text
    lea rcx, [rsp + 0xd0]
    lea rdx, [rsp + 0x160]
    call cute_cave_into
    lea rcx, [rsp + 0x40]
    lea rdx, [rsp + 0xd0]
    call cute_cave_into
    add r12, 8
    dec r13d
    jnz 2b
    // 2 pixels from the left: an empty box.
    lea rcx, [rsp + 0xd0]
    mov dl, 2
    call cute_cave_line
    lea rcx, [rsp + 0xd0]
    call cute_cave_space
    lea rcx, [rsp + 0xd0]
    lea rdx, [rsp + 0x40]
    call cute_cave_into
    // Discord's things, and 4 pixels below them ours.
    lea rcx, [rsp + 0x160]
    mov dl, 4
    call cute_cave_column
    cmp qword ptr [rbx], 0
    je 4f
    lea rcx, [rsp + 0x160]
    mov rdx, rbx
    call [rip + D + 0x70]
4:  lea rcx, [rsp + 0x160]
    lea rdx, [rsp + 0xd0]
    call cute_cave_into
    mov rcx, rbx
    lea rdx, [rsp + 0x160]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
5:  mov rax, rbx
    add rsp, 0x200
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Notes whose members are about to be listed, from what they're drawn from in rbx, and goes on with the function in r11.
cute_cave_members:
    xor r10d, r10d
    mov rax, [rip + D + 0x1128]
    cmp qword ptr [rbx + rax], 1
    jne 1f
    mov rax, [rip + D + 0x1130]
    mov r10, [rbx + rax]
    bts r10, 61
    bts r10, 62
1:  mov [rip + D + 0x1150], r10
    mov rax, [rip + D + 0x1138]
    mov rax, [rbx + rax]
    mov [rip + D + 0x1118], rax
    // What the list compares before it makes a row again: a number for each, and one for all of them. Discord counts in the lower halves;
    // the upper ones say what's in the table, so that the first row is new when the numbers are, and all are when it's higher.
    cmp qword ptr [rip + D + 0x1140], 0
    je 3f
    push rcx
    push rdx
    push r8
    call cute_cave_find
    xor ecx, ecx
    xor edx, edx
    test r10, r10
    jz 2f
    mov ecx, [r10 + 112]
    mov edx, [r10 + 120]
2:  mov r8, [rip + D + 0x1140]
    add r8, rbx
    mov rax, [rip + D + 0x1148]
    cmp qword ptr [r8 + 0x10], 0
    je 2f
    mov [r8 + rax + 4], edx
    mov rax, [r8 + 8]
    mov [rax + 12], ecx
2:  pop r8
    pop rdx
    pop rcx
3:  jmp r11

// How high row rdx of the list of members is (rcx: the heights): the first one has room for how many members there are.
cute_cave_height:
    sub rsp, 0x38
    mov [rsp + 0x20], rdx
    mov rax, [rcx]
    mov [rsp + 0x28], rax
    call [rip + D + 0x1120]
    cmp qword ptr [rsp + 0x20], 0
    jne 1f
    mov rax, [rsp + 0x28]
    cmp rax, [rip + D + 0x1118]
    jne 1f
    mov r10, [rip + D + 0x1150]
    call cute_cave_find
    test r10, r10
    jz 1f
    cvtsi2ss xmm1, dword ptr [r10 + 120]
    addss xmm0, xmm1
1:  add rsp, 0x38
    ret

// Makes row rdx of the list of members with the function in r11. If the table has a row for the server `cute_cave_members` noted, how
// many members there are goes above the first one, each number in a box of its own.
cute_cave_member:
    mov r10, [rip + D + 0x1150]
    test rdx, rdx
    jz 1f
2:  jmp r11
1:  call cute_cave_find
    test r10, r10
    jz 2b
    cmp word ptr [r10 + 8], 0
    jz 2b
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x50
    mov r13, [r10]
    lea rdi, [r10 + 8]
    call r11
    mov rbx, rax
    // Below each other: some space, the lines, and what was there.
    call [rip + D + 0x960]
    mov [rsp + 0x40], rax
    lea rcx, [rax + 0x10]
    mov r12d, 0xff
    call 6f
    xor r12d, r12d
1:  mov cl, 14
    call cute_cave_side
    mov rcx, rax
    call [rip + D + 0x1108]
    mov rsi, rax
2:  lea rcx, [rsi + 0x10]
    call 6f
    inc r12d
    cmp word ptr [rdi + r12 * 8], 0
    jz 3f
    test byte ptr [rdi + r12 * 8 + 2], 1
    jz 2b
3:  mov rcx, [rsp + 0x40]
    mov rdx, rsi
    call [rip + D + 0x918]
    mov [rsp + 0x40], rax
    cmp word ptr [rdi + r12 * 8], 0
    jz 4f
    // Another line.
    lea rcx, [rax + 0x10]
    mov esi, r12d
    mov r12d, 0xfe
    call 6f
    mov r12d, esi
    jmp 1b
4:  mov rcx, rax
    mov rdx, rbx
    call [rip + D + 0x918]
    add rsp, 0x50
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret
    // Number r12 of those, into the box at rcx.
6:  sub rsp, 0x28
    mov eax, r12d
    shl eax, 16
    or eax, 0xfffc
    mov [rsp + 0x50], rax
    mov [rsp + 0x58], r13
    mov qword ptr [rsp + 0x60], 0
    lea eax, [r12 + 1]
    shl rax, 56
    xor rax, r13
    mov [rsp + 0x68], rax
    lea rdx, [rsp + 0x50]
    call cute_cave_node
    add rsp, 0x28
    ret

// Draws one of the numbers above the list of members, with its icon, as a child at rcx: -4 at rdx, then which one as 16 bits, the table's
// row, and a number for the id. It says what it is when it's pointed at. Without the row or with 255 it's only 16 pixels of space, with 254 14.
cute_cave_counted:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x200
    mov rbx, rcx
    mov rsi, rdx
    movzx edi, word ptr [rdx + 2]
    cmp edi, 0xfe
    jae 7f
    mov r10, [rdx + 8]
    call cute_cave_find
    test r10, r10
    jz 7f
    mov eax, [r10 + 124]
    lea r13, [rip + T]
    mov eax, [r13 + rax * 4]
    test eax, eax
    jz 7f
    add r13, rax
    // The texts: both of each number, one after the other.
    add r13, 4
    lea ecx, [rdi + rdi]
    jrcxz 2f
1:  mov eax, [r13]
    lea r13, [r13 + rax + 4]
    dec ecx
    jnz 1b
2:  lea rcx, [rsp + 0x1d0]
    lea rdx, [r10 + rdi * 8 + 8]
    call cute_cave_icon
    lea rcx, [rsp + 0x20]
    mov dl, 8
    call cute_cave_line
    lea rcx, [rsp + 0x20]
    lea rdx, [rsp + 0x1d0]
    call [rip + D + 0x70]
    lea rcx, [rsp + 0xb0]
    lea rdx, [r13 + 4]
    mov r8d, [r13]
    lea r13, [rdx + r8]
    mov r9d, 16
    mov eax, 0x80848eff
    mov r10d, 0x23a55aff
    test edi, edi
    cmovz eax, r10d
    call cute_cave_text
    lea rcx, [rsp + 0x20]
    lea rdx, [rsp + 0xb0]
    call cute_cave_into
    lea r12, [rsp + 0x140]
    mov rcx, r12
    lea rdx, [rsp + 0x20]
    mov r8, [rsi + 24]
    call cute_cave_id
    lea rdx, [r13 + 4]
    mov r8d, [r13]
    call cute_cave_says
    mov rcx, rbx
    mov rdx, r12
    call [rip + D + 0x9b0]
    jmp 9f
7:  lea rcx, [rsp + 0x20]
    mov eax, 14
    mov edx, 16
    cmp edi, 0xfe
    cmove edx, eax
    call cute_cave_column
    lea rcx, [rsp + 0x20]
    call cute_cave_space
    lea rcx, [rsp + 0x20]
    call cute_cave_space
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
9:  add rsp, 0x200
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Makes the times of what the card of somebody in a voice channel shows with the function in r11 (rcx: for the result,
// rdx: what they are made from, with the window at +30 and the app at +38), and ours: how long they have been there.
// Like Discord's, it makes the card again every second.
cute_cave_clock:
    push rbx
    push rsi
    push rdi
    push r12
    sub rsp, 0x68
    mov rsi, [rdx + 0x30]
    mov rdi, [rdx + 0x38]
    call r11
    mov rbx, rax
    mov qword ptr [rip + D + 0xaf0], 0
    mov rax, [rip + D + 0xad8]
    mov r10, [rbp + rax]
    mov [rsp + 0x38], r10
    call cute_cave_find
    test r10, r10
    jz 1f
    mov r8d, [r10 + 120]
    test r8d, r8d
    jz 1f
    imul r8, r8, 1000
    mov byte ptr [rsp + 0x30], 5
    mov byte ptr [rsp + 0x40], 0x18
    lea rax, [rip + D + 0xc0]
    mov [rsp + 0x48], rax
    mov rax, [rip + D + 0xa8]
    mov [rsp + 0x50], rax
    mov rcx, [rip + D + 0xae0]
    add rcx, rbp
    lea rdx, [rsp + 0x30]
    xor r9d, r9d
    mov [rsp + 0x20], rsi
    mov [rsp + 0x28], rdi
    call [rip + D + 0xae8]
    test al, 1
    jz 1f
    inc rdx
    mov [rip + D + 0xaf0], rdx
1:  mov rax, rbx
    add rsp, 0x68
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Puts the top (rdx) into that card (rcx) with the function in r11, which returns the card, and that time below it.
// What comes next is in r12, or 0.
cute_cave_card:
    push rbx
    sub rsp, 0x40
    call r11
    mov rbx, rax
    mov rax, [rip + D + 0xaf0]
    test rax, rax
    jz 1f
    mov qword ptr [rip + D + 0xaf0], 0
    dec rax
    mov qword ptr [rsp + 0x20], -1
    mov [rsp + 0x28], rax
    mov [rsp + 0x30], r12
    mov [rsp + 0x38], rax
    lea rcx, [rbx + 0x10]
    lea rdx, [rsp + 0x20]
    call cute_cave_node
1:  mov rax, rbx
    add rsp, 0x40
    pop rbx
    ret

// Writes eax at rdi, with at least ecx digits, and moves rdi behind it.
cute_cave_digits:
    xor edx, edx
    mov r8d, 10
    div r8d
    dec ecx
    test eax, eax
    jnz 1f
    test ecx, ecx
    jle 2f
1:  push rdx
    call cute_cave_digits
    pop rdx
2:  add dl, 0x30
    mov [rdi], dl
    inc rdi
    ret
// A part of a time, from eax, and what's between it and the next one.
.macro part letter
    mov ecx, 2
    sub ecx, r12d
    call cute_cave_digits
    mov eax, \letter + 0x2000
    mov ecx, 0x3a
    test r12d, r12d
    cmovz eax, ecx
    mov [rdi], ax
    lea rdi, [rdi + r12 + 1]
.endm
// Writes the seconds in eax as a time at rdi, and moves that behind it.
cute_cave_time:
    push rsi
    push r12
    push r13
    movzx r12d, byte ptr [rip + D + 0xaf8]
    xor edx, edx
    mov ecx, 86400
    div ecx
    mov esi, edx
    mov r13d, eax
    test eax, eax
    jz 1f
    mov ecx, 1
    call cute_cave_digits
    mov word ptr [rdi], 0x2064
    add rdi, 2
1:  mov eax, esi
    xor edx, edx
    mov ecx, 3600
    div ecx
    mov esi, edx
    or r13d, eax
    jz 1f
    part 0x68
1:  mov eax, esi
    xor edx, edx
    mov ecx, 60
    div ecx
    mov esi, edx
    or r13d, eax
    jnz 2f
    test r12d, r12d
    jnz 1f
2:  part 0x6d
1:  mov eax, esi
    part 0x73
    // Without what would be between it and the next.
    dec rdi
    pop r13
    pop r12
    pop rsi
    ret
// Makes how long you've been in a voice channel as a child at rcx, for the voice panel, which is made again every second then.
// The window is in r9, the app in r8.
cute_cave_elapsed:
    push rbx
    push rsi
    push rdi
    sub rsp, 0x140
    mov rbx, rcx
    mov rsi, r9
    mov rdi, r8
    mov rcx, r9
    mov rdx, r8
    call [rip + D + 0xdd0]
    // What news go through; only looked at, so nobody else has to know.
    movups xmm0, [rax]
    movups xmm1, [rax + 0x10]
    movups [rsp + 0x60], xmm0
    movups [rsp + 0x70], xmm1
    movups xmm0, [rax + 0x20]
    mov rcx, [rax + 0x30]
    movups [rsp + 0x80], xmm0
    mov [rsp + 0x90], rcx
    mov byte ptr [rsp + 0x30], 5
    mov qword ptr [rsp + 0x38], 1
    mov byte ptr [rsp + 0x40], 0x18
    lea rax, [rip + D + 0xc0]
    mov [rsp + 0x48], rax
    mov rax, [rip + D + 0xa8]
    mov [rsp + 0x50], rax
    lea rcx, [rsp + 0x60]
    lea rdx, [rsp + 0x30]
    imul r8, [rip + D + 0xdc8], 1000
    xor r9d, r9d
    mov [rsp + 0x20], rsi
    mov [rsp + 0x28], rdi
    call [rip + D + 0xae8]
    test al, 1
    mov eax, 0
    cmovnz eax, edx
    lea rdi, [rsp + 0x30]
    call cute_cave_time
    lea rcx, [rsp + 0xa0]
    lea rdx, [rsp + 0x30]
    mov r8d, edi
    sub r8d, edx
    mov r9d, 0x8000000c
    mov eax, 0x45a366ff
    call cute_cave_text
    mov rcx, rbx
    lea rdx, [rsp + 0xa0]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
    add rsp, 0x140
    pop rdi
    pop rsi
    pop rbx
    ret
// Puts the name of your voice channel (rdx) into the voice panel's text (rcx) with the function in r11, which returns that, and the time below it.
// Runs in place of looking up the channel whose id is at rdx, where Discord decides what opening it does. Voice channels that can't be
// joined (one of their icons is `CLOSED`) are given back as text channels, so that they open instead of being joined.
cute_cave_kind:
    push rbx
    sub rsp, 0x20
    mov rbx, [rdx]
    call r11
    test rax, rax
    jz 9f
    mov r10, rbx
    mov rbx, rax
    call cute_cave_find
    mov rax, rbx
    test r10, r10
    jz 9f
    mov ecx, 13
1:  add r10, 8
    cmp word ptr [r10], 0
    jz 9f
    cmp byte ptr [r10 + 4], 8
    je 2f
    dec ecx
    jnz 1b
    jmp 9f
2:  mov r9, [rip + D + 0xe78]
    lea r8, [rip + D + 0xe80]
    xor ecx, ecx
3:  movups xmm0, [rax + rcx]
    movups [r8 + rcx], xmm0
    add rcx, 16
    cmp rcx, r9
    jbe 3b
    mov word ptr [r8 + r9], 0
    mov rax, r8
9:  add rsp, 0x20
    pop rbx
    ret

cute_cave_panel:
    push rbx
    sub rsp, 0x40
    call r11
    mov rbx, rax
    cmp qword ptr [rip + D + 0xdc8], 0
    je 1f
    mov qword ptr [rsp + 0x20], -3
    mov qword ptr [rsp + 0x28], 0
    mov qword ptr [rsp + 0x30], 0
    mov qword ptr [rsp + 0x38], 1
    lea rcx, [rax + 0x10]
    lea rdx, [rsp + 0x20]
    call cute_cave_node
1:  mov rax, rbx
    add rsp, 0x40
    pop rbx
    ret
// Makes "In voice for " and a time as a child at rcx, from the seconds at rdx + 8. With 0 at rdx + 16 nothing comes below.
cute_cave_timer:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x210
    mov rbx, rcx
    mov eax, [rdx + 8]
    mov rcx, [rdx + 16]
    mov [rsp + 0x200], rcx
    movups xmm0, [rip + 9f]
    movups [rsp + 0x20], xmm0
    lea rdi, [rsp + 0x20 + 13]
    call cute_cave_time
    lea rcx, [rsp + 0xe0]
    lea rdx, [rsp + 0x20]
    mov r8d, edi
    sub r8d, edx
    mov r9d, 0x8000000f
    mov eax, 0x45a366ff
    call cute_cave_text
    lea rcx, [rsp + 0x50]
    mov dl, 12
    call cute_cave_column
    lea rcx, [rsp + 0x50]
    call cute_cave_space
    lea rcx, [rsp + 0x50]
    lea rdx, [rsp + 0xe0]
    call cute_cave_into
    cmp qword ptr [rsp + 0x200], 0
    jne 1f
    lea rcx, [rsp + 0x50]
    call cute_cave_space
1:  // 16 pixels from the left, like the name above.
    lea rcx, [rsp + 0xe0]
    mov dl, 16
    call cute_cave_line
    lea rcx, [rsp + 0xe0]
    call cute_cave_space
    lea rcx, [rsp + 0xe0]
    lea rdx, [rsp + 0x50]
    call cute_cave_into
    mov rcx, rbx
    lea rdx, [rsp + 0xe0]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
    add rsp, 0x210
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret
9:  .ascii "In voice for    "

// Puts typing dots into the line at rcx.
cute_cave_dots:
    push rbx
    sub rsp, 0x90
    mov rbx, rcx
    lea rcx, [rsp + 0x40]
    lea rdx, [rip + D + 0xc0]
    mov r8d, 15
    lea r9, [rip + D + 0x90]
    call [rip + D + 0x30]
    mov rax, [rip + D + 0x40]
    mov dword ptr [rsp + rax + 0x40], 0x40c00000
    lea rcx, [rsp + 0x20]
    lea rdx, [rsp + 0x40]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x38]
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x70]
    add rsp, 0x90
    pop rbx
    ret

// Whether the table's row at r10 (or 0) has an icon for the place in al. Changes only rax.
cute_cave_shown:
    push r10
    test r10, r10
    jz 2f
1:  add r10, 8
    cmp word ptr [r10], 0
    jz 2f
    test [r10 + 2], al
    jz 1b
    pop r10
    mov eax, 1
    ret
2:  pop r10
    xor eax, eax
    ret

// Makes a line at rcx for things next to each other, dl pixels apart, or overlapping by that if it's negative.
cute_cave_line:
    push rbx
    push rsi
    sub rsp, 0xb8
    mov rbx, rcx
    movsx esi, dl
    lea rcx, [rsp + 0x20]
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x50]
    lea rcx, [rsp + 0x20]
    mov rdx, rbx
    call [rip + D + 0x58]
    mov ecx, esi
    neg ecx
    cmovs ecx, esi
    call [rip + D + 0x60]
    movaps xmm2, xmm0
    test esi, esi
    jns 1f
    xorps xmm2, xmm2
    subss xmm2, xmm0
1:
    mov rcx, rbx
    lea rdx, [rsp + 0x20]
    call [rip + D + 0x68]
    add rsp, 0xb8
    pop rsi
    pop rbx
    ret

// Puts the icons in the table's row at rdx that belong into the place in r8 into the line at rcx.
cute_cave_fill:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x60
    mov rbx, rcx
    mov rdi, rdx
    mov esi, r8d
    mov r13, rdx
    mov r12d, 15
1:  add rdi, 8
    cmp word ptr [rdi], 0
    jz 3f
    test [rdi + 2], sil
    jz 2f
    movzx eax, byte ptr [rdi + 4]
    dec eax
    cmp eax, 7
    jae 5f
    cmp qword ptr [rip + D + 0x990], 0
    je 5f
    mov rcx, [r13]
    mov rdx, rdi
    lea r8, [rsp + 0x20]
    mov r9d, esi
    mov r10, [rip + D + 0x9f8]
    mov eax, [r13 + 124]
    call cute_cave_what_of
    lea rcx, [rsp + 0x40]
    mov rdx, r8
    mov r8, [rip + D + 0xfc8]
    call cute_cave_tip
    jmp 6f
5:  lea rcx, [rsp + 0x40]
    mov rdx, rdi
    call cute_cave_icon
6:  mov rcx, rbx
    lea rdx, [rsp + 0x40]
    call [rip + D + 0x70]
2:  dec r12d
    jnz 1b
3:  add rsp, 0x60
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Notes the app, which is at rax from rbp. Until it's known (0) our icons have no colours of Discord's. Changes only rax.
cute_cave_app:
    test rax, rax
    jz 1f
    mov rax, [rbp + rax]
    mov [rip + D + 0xfc8], rax
1:  ret

// In place of `or dl, [rbp + ..]`, the last reason to make what follows the author's name; our icons are another one.
// Changes nothing else. The message is in r12.
cute_cave_reason:
    push rax
    push r10
    mov rax, [rip + D + 0xfd8]
    call cute_cave_app
    mov rax, [rip + D + 0x948]
    or dl, [rbp + rax]
    mov rax, [rip + D + 0x950]
    mov r10, [r12 + rax]
    add r10, [rip + D + 0x940]
    mov r10, [r10]
    call cute_cave_find
    mov eax, 16
    call cute_cave_shown
    or dl, al
    pop r10
    pop rax
    ret

// Puts the first thing after the author's name (or none) into its line with the function in r11, then our icons.
// What the line is made from is in rbx.
cute_cave_message:
    mov rax, [rip + D + 0x930]
    mov rax, [rbx + rax]
    mov [rip + D + 0x9f8], rax
    add rax, [rip + D + 0x938]
    mov r10, [rax]
    add r10, [rip + D + 0x940]
    mov r10, [r10]
    mov eax, 16
    jmp cute_cave_after

// Puts a direct message's name into its line with the function in r11, then our icons for whom it's with.
// What the row is made from is at a place from rbp, and starts with whether it's with one person, and who.
cute_cave_dm:
    mov rax, [rip + D + 0xfd0]
    call cute_cave_app
    mov rax, [rip + D + 0x958]
    mov rax, [rbp + rax]
    mov r10, [rax + 8]
    mov [rip + D + 0x9f8], r10
    cmp dword ptr [rax], 1
    mov eax, 32
    je cute_cave_after
    jmp r11

// Puts something into a line with the function in r11, then the icons of r10 for the place in al, if there are any.
cute_cave_after:
    push rax
    call cute_cave_find
    mov eax, [rsp]
    call cute_cave_shown
    test eax, eax
    pop rax
    jnz 1f
    jmp r11
1:  push rbx
    push rsi
    push rdi
    sub rsp, 0x160
    mov edi, eax
    mov rsi, rcx
    mov rbx, r10
    call r11
    lea rcx, [rsp + 0x20]
    mov dl, 2
    call cute_cave_line
    // Two empty boxes: 4 pixels between the name and the icons.
    .rept 2
    lea rcx, [rsp + 0xb0]
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    lea rcx, [rsp + 0x140]
    lea rdx, [rsp + 0xb0]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
    lea rcx, [rsp + 0x20]
    lea rdx, [rsp + 0x140]
    call [rip + D + 0x70]
    .endr
    lea rcx, [rsp + 0x20]
    mov rdx, rbx
    mov r8d, edi
    call cute_cave_fill
    lea rcx, [rsp + 0x140]
    lea rdx, [rsp + 0x20]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
    mov rcx, rsi
    lea rdx, [rsp + 0x140]
    call [rip + D + 0x70]
    mov rax, rsi
    add rsp, 0x160
    pop rdi
    pop rsi
    pop rbx
    ret

// A new line for things next to each other, cl pixels apart, that may shrink.
cute_cave_side:
    sub rsp, 0x28
    call [rip + D + 0x60]
    movss [rsp + 0x20], xmm0
    call [rip + D + 0x960]
    mov rcx, rax
    call [rip + D + 0x968]
    mov rcx, rax
    call [rip + D + 0x970]
    mov rcx, rax
    call [rip + D + 0x978]
    mov rcx, rax
    movss xmm1, [rsp + 0x20]
    call [rip + D + 0x980]
    add rsp, 0x28
    ret

// Puts the box with a profile's name at rdx into the one at rcx with the function in r11, which returns that.
// If there are icons for them, a line with the name and the icons goes there instead, made like Discord's for a name with a tag.
// What it's made from is in rsi.
cute_cave_profile:
    mov rax, [rip + D + 0x988]
    mov r10, [rsi + rax]
    call cute_cave_find
    mov eax, 64
    call cute_cave_shown
    test eax, eax
    jnz 1f
    jmp r11
1:  push rbx
    push rdi
    push r12
    push r13
    sub rsp, 0x38
    mov rbx, rcx
    mov rdi, rdx
    mov r12, r10
    mov r13, r11
    mov cl, 6
    call cute_cave_side
    mov rcx, rax
    mov rdx, rdi
    call r13
    mov rdi, rax
    lea rcx, [rax + 0x10]
    mov rdx, r12
    mov r8d, 64
    call cute_cave_icons
    mov rcx, rbx
    mov rdx, rdi
    call r13
    add rsp, 0x38
    pop r13
    pop r12
    pop rdi
    pop rbx
    ret

// Puts a profile's avatar (1 in r10d) or banner (2) at rdx into its box at rcx with the function in r11, which returns that, and then
// something over it that can be clicked. What the profile is made from is in r12. A popout (0) opens the whole profile when its avatar
// is clicked, and in a preview (3) there's nothing to see.
cute_cave_picture:
    push rbx
    push rsi
    sub rsp, 0x48
    mov ebx, r10d
    call r11
    mov rsi, rax
    cmp qword ptr [rip + D + 0xdc0], 0
    je 3f
    mov rcx, [rip + D + 0xd80]
    movzx ecx, byte ptr [r12 + rcx]
    cmp ecx, 3
    jae 3f
    cmp ebx, 1
    jne 1f
    test ecx, ecx
    jz 3f
    jmp 2f
1:  mov rax, [rip + D + 0xd88]
    cmp qword ptr [r12 + rax], 0
    jne 2f
    mov rax, [rip + D + 0xd90]
    cmp dword ptr [r12 + rax], 2
    je 3f
    mov rax, [rip + D + 0xd98]
    cmp qword ptr [r12 + rax], -1
    je 3f
2:  mov rax, [rip + D + 0xd78]
    mov rax, [r12 + rax]
    mov qword ptr [rsp + 0x20], 0xfffe
    mov [rsp + 0x28], rax
    shl ecx, 8
    or ecx, ebx
    mov [rsp + 0x30], rcx
    ror rcx, 8
    xor rax, rcx
    mov [rsp + 0x38], rax
    lea rcx, [rsi + 0x10]
    lea rdx, [rsp + 0x20]
    call cute_cave_node
3:  mov rax, rsi
    add rsp, 0x48
    pop rsi
    pop rbx
    ret

// Puts the picture of an open direct message at rdx into its box at rcx with the function in r11, which returns that, and then
// something over it that can be clicked. In r10d there's what `cute_cave_view` tells: 3 at the top, 4 where the messages start.
cute_cave_open_picture:
    push rsi
    sub rsp, 0x40
    mov [rsp + 0x38], r10
    call r11
    mov rsi, rax
    cmp qword ptr [rip + D + 0xdc0], 0
    je 1f
    mov rcx, [rsp + 0x38]
    mov qword ptr [rsp + 0x20], 0xfffe
    mov qword ptr [rsp + 0x28], 1
    mov [rsp + 0x30], rcx
    lea rcx, [rsi + 0x10]
    lea rdx, [rsp + 0x20]
    call cute_cave_node
1:  mov rax, rsi
    add rsp, 0x40
    pop rsi
    ret

// WhoReacted: makes the avatars in the box at rcx clickable, and returns it. At rdx is how many there are, .., (24) 48 bytes
// for each, and then whose they are. Up to 5 are shown, or 4 and how many more; they're 20 pixels wide and overlap by 6.
cute_cave_reactors:
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x40
    mov rsi, rcx
    mov rdi, rdx
    mov r12, [rdx]
    imul rax, r12, 48
    lea r13, [rdx + rax + 24]
    cmp r12, 5
    jbe 1f
    mov r12d, 4
1:  xor ebx, ebx
2:  cmp rbx, r12
    jae 3f
    // Each up to where the next one starts.
    imul eax, ebx, 14
    lea ecx, [rbx + 1]
    mov edx, 14
    mov r8d, 20
    cmp rcx, [rdi]
    cmove edx, r8d
    shl rdx, 32
    shl eax, 16
    or rax, rdx
    or rax, 0xfffe
    mov [rsp + 0x20], rax
    mov rax, [r13 + rbx * 8]
    mov [rsp + 0x28], rax
    mov qword ptr [rsp + 0x30], 5
    lea rax, [rdi + rbx]
    mov [rsp + 0x38], rax
    lea rcx, [rsi + 0x10]
    lea rdx, [rsp + 0x20]
    call cute_cave_node
    inc ebx
    jmp 2b
3:  mov rax, rsi
    add rsp, 0x40
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// What stands behind the username on a profile, at rdx: 1, the server's tag if there is one, .. and the badges.
cute_cave_tagged:
    xor eax, eax
    cmp qword ptr [rdx + 8], 0
    setne al
    mov [rip + D + 0xb8], rax
    jmp r11

// Joins two lists of boxes at rdx for a profile, the second of which is made by the function above: start, now, room and end
// of each. The icons go behind the tag there, which is before the badges. What the profile is made from is in rsi.
cute_cave_badges:
    mov rax, [rip + D + 0x988]
    mov r10, [rsi + rax]
    call cute_cave_find
    mov eax, 128
    call cute_cave_shown
    test eax, eax
    jnz 1f
    jmp r11
1:  push rbx
    push rdi
    push r12
    push r13
    sub rsp, 0x58
    mov rbx, rcx
    mov rdi, rdx
    mov r12, r10
    mov r13, r11
    mov cl, 4
    call cute_cave_side
    mov [rsp + 0x48], rax
    lea rcx, [rax + 0x10]
    mov rdx, r12
    mov r8d, 128
    call cute_cave_icons
    // The list as it was: room, start, length.
    mov rcx, [rdi + 0x30]
    mov rdx, [rdi + 0x20]
    mov r12, [rdi + 0x38]
    sub r12, rdx
    shr r12, 3
    mov [rsp + 0x30], rcx
    mov [rsp + 0x38], rdx
    mov [rsp + 0x40], r12
    cmp r12, rcx
    jne 2f
    lea rcx, [rsp + 0x30]
    call [rip + D + 0xf8]
2:  mov rcx, [rsp + 0x30]
    mov rdx, [rsp + 0x38]
    mov [rdi + 0x30], rcx
    mov [rdi + 0x20], rdx
    mov [rdi + 0x28], rdx
    lea rax, [rdx + r12 * 8 + 8]
    mov [rdi + 0x38], rax
3:  cmp r12, [rip + D + 0xb8]
    jbe 4f
    mov rax, [rdx + r12 * 8 - 8]
    mov [rdx + r12 * 8], rax
    dec r12
    jmp 3b
4:  mov rax, [rsp + 0x48]
    mov [rdx + r12 * 8], rax
    mov rcx, rbx
    mov rdx, rdi
    call r13
    add rsp, 0x58
    pop r13
    pop r12
    pop rdi
    pop rbx
    ret

// Puts your username (rdx) into its box (rcx) in the popout over your panel: what comes out is a line with that box and
// your platforms, which are in the table for the id 1. Discord's badges come behind it, if there are any.
cute_cave_account:
    push rbx
    push rdi
    sub rsp, 0x28
    call r11
    mov r10d, 1
    mov dword ptr [rsp + 0x20], 128
    mov dword ptr [rsp + 0x24], 4
2:  mov rbx, rax
    call cute_cave_find
    mov eax, [rsp + 0x20]
    call cute_cave_shown
    test eax, eax
    jz 1f
    mov rdi, r10
    mov cl, [rsp + 0x24]
    call cute_cave_side
    mov rcx, rax
    mov rdx, rbx
    call [rip + D + 0x918]
    mov rbx, rax
    lea rcx, [rax + 0x10]
    mov rdx, rdi
    mov r8d, [rsp + 0x20]
    call cute_cave_icons
1:  mov rax, rbx
    add rsp, 0x28
    pop rdi
    pop rbx
    ret
// The same for the name (rdx) on a small profile, with the icons next to it. What the profile is made from is in rdi.
cute_cave_small_name:
    push rbx
    push rdi
    sub rsp, 0x28
    call r11
    mov r10, [rip + D + 0xe88]
    mov r10, [rdi + r10]
    mov dword ptr [rsp + 0x20], 64
    mov dword ptr [rsp + 0x24], 6
    jmp 2b

// Puts the badges on a small profile (rdx, 0 without any) into the list of what's under the name (rcx), with the icons before them.
// What the profile is made from is in rdi.
cute_cave_small_badges:
    mov r10, [rip + D + 0xe88]
    mov r10, [rdi + r10]
    call cute_cave_find
    mov eax, 128
    call cute_cave_shown
    test eax, eax
    jnz 1f
    jmp r11
1:  push rbx
    push rsi
    push r12
    push r13
    sub rsp, 0x28
    mov rbx, rcx
    mov rsi, rdx
    mov r12, r10
    mov r13, r11
    mov cl, 4
    call cute_cave_side
    mov [rsp + 0x20], rax
    lea rcx, [rax + 0x10]
    mov rdx, r12
    mov r8d, 128
    call cute_cave_icons
    mov rcx, rbx
    mov rdx, [rsp + 0x20]
    call r13
    mov rcx, rbx
    mov rdx, rsi
    call r13
    add rsp, 0x28
    pop r13
    pop r12
    pop rsi
    pop rbx
    ret

// Puts the name into its line on a profile's embed, which leaves room between things, and the icons behind it.
cute_cave_embed:
    push rbx
    push rdi
    sub rsp, 0x28
    mov rax, [rip + D + 0xd40]
    mov r10, [rbp + rax]
    call cute_cave_find
    mov rdi, r10
    call r11
    mov rbx, rax
    test rdi, rdi
    jz 1f
    lea rcx, [rax + 0x10]
    mov rdx, rdi
    mov r8d, 128
    call cute_cave_icons
1:  mov rax, rbx
    add rsp, 0x28
    pop rdi
    pop rbx
    ret

// The entry about who is typing in the channel r10, or 0. Changes only rax.
cute_cave_typing:
    push rdx
    lea rdx, [rip + D + 0x108]
    mov eax, [rip + D + 0x100]
1:  dec eax
    js 2f
    cmp r10, [rdx + rax * 8]
    jne 1b
    lea rdx, [rip + D + 0xb00]
    movzx eax, word ptr [rdx + rax * 2]
    pop rdx
    ret
2:  pop rdx
    xor eax, eax
    ret

// Makes the row of the text channel at rcx with the function in r11, after changing its icon and look.
cute_cave_text_row:
    mov rax, [rip + D + 0xd8]
    mov r10, [rcx + rax]
    call cute_cave_typing
    mov [rip + D + 0x928], rax
    test eax, eax
    cmovnz rax, r10
    // Only if what makes them was found.
    cmp qword ptr [rip + D + 0x910], 0
    cmovz rax, [rip + D + 0x910]
    mov [rip + D + 0x920], rax
    call cute_cave_find
    mov [rip + D + 0xd0], r10
    test r10, r10
    jz 4f
    push rdx
1:  add r10, 8
    mov dx, [r10]
    test dx, dx
    jz 3f
    test byte ptr [r10 + 2], 2
    jz 2f
    mov rax, [rip + D + 0xe0]
    mov [rcx + rax], dx
2:  test byte ptr [r10 + 2], 8
    jz 5f
    mov rax, [rip + D + 0xe8]
    mov byte ptr [rcx + rax], 1
    // Hidden ones have a page of their own (8 or 9), and no buttons to invite somebody or to edit them.
5:  mov al, [r10 + 4]
    sub al, 8
    cmp al, 1
    ja 1b
    mov rax, [rip + D + 0x1100]
    test rax, rax
    jz 1b
    mov word ptr [rcx + rax], 0
    jmp 1b
3:  pop rdx
4:  forward
    mov qword ptr [rip + D + 0xd0], 0
    mov qword ptr [rip + D + 0x920], 0
    back

// Makes the line with its icon and name with the function in r11, and puts icons and typing dots at its end.
cute_cave_text_line:
    push rbx
    sub rsp, 0x40
    call r11
    mov rbx, rax
    mov rdx, [rip + D + 0xd0]
    test rdx, rdx
    jz 1f
    lea rcx, [rax + 0x10]
    mov r8d, 4
    call cute_cave_icons
1:  mov rcx, [rip + D + 0x920]
    test rcx, rcx
    jz 2f
    // Who it is with dots of ours, or just Discord's dots.
    cmp qword ptr [rip + D + 0xa80], 0
    je 3f
    mov qword ptr [rsp + 0x20], 0
    mov [rsp + 0x28], rcx
    mov rax, [rip + D + 0x928]
    mov [rsp + 0x30], rax
    mov [rsp + 0x38], rcx
    lea rcx, [rbx + 0x10]
    lea rdx, [rsp + 0x20]
    call cute_cave_node
    test eax, eax
    jnz 2f
    mov rcx, [rip + D + 0x920]
3:  mov edx, 0xa6a6a6ff
    mov eax, 0x40c00000
    movd xmm2, eax
    mov eax, 0x3f800000
    movd xmm3, eax
    call [rip + D + 0x910]
    mov rcx, rbx
    mov rdx, rax
    call [rip + D + 0x918]
    mov rbx, rax
2:  mov rax, rbx
    add rsp, 0x40
    pop rbx
    ret

// Makes the row of the voice channel at rdx with the function in r11, and notes what goes to its end:
// 1 typing dots, 2 icons. 4: it looks muted. 8: it can't be joined.
cute_cave_row:
    push rcx
    mov rax, [rip + D + 0xd8]
    mov r10, [rdx + rax]
    call cute_cave_typing
    mov [rip + D + 0x928], rax
    mov [rip + D + 0x920], r10
    xor ecx, ecx
    test eax, eax
    setnz cl
    call cute_cave_find
    mov [rip + D + 0xd0], r10
    test r10, r10
    jz 5f
3:  add r10, 8
    cmp word ptr [r10], 0
    jz 5f
    cmp byte ptr [r10 + 4], 8
    jne 6f
    or ecx, 8
6:  test byte ptr [r10 + 2], 4
    jz 4f
    or ecx, 2
4:  test byte ptr [r10 + 2], 8
    jz 3b
    or ecx, 4
    jmp 3b
5:  mov [rip + D + 0x88], cl
    pop rcx
    forward
    mov byte ptr [rip + D + 0x88], 0
    mov qword ptr [rip + D + 0xd0], 0
    mov qword ptr [rip + D + 0x920], 0
    back

// Finishes the row's list item at rcx with the function in r11, and puts icons and typing dots at its end,
// after what may already be there.
cute_cave_end_of_row:
    test byte ptr [rip + D + 0x88], 3
    jnz 1f
    jmp r11
1:  push rbx
    push rsi
    push rdi
    push r12
    sub rsp, 0x1c8
    mov rbx, rcx
    call r11
    mov rsi, [rip + D + 0x80]
    add rsi, rbx
    // A line for them all.
    lea rcx, [rsp + 0x130]
    mov dl, 6
    call cute_cave_line
    cmp qword ptr [rsi], 0
    je 2f
    lea rcx, [rsp + 0x130]
    mov rdx, rsi
    call [rip + D + 0x70]
2:  test byte ptr [rip + D + 0x88], 2
    jz 5f
    lea rcx, [rsp + 0x130]
    mov rdx, [rip + D + 0xd0]
    mov r8d, 4
    call cute_cave_fill
5:  test byte ptr [rip + D + 0x88], 1
    jz 6f
    cmp qword ptr [rip + D + 0xa80], 0
    jne 7f
    lea rcx, [rsp + 0x130]
    call cute_cave_dots
    jmp 6f
7:  mov qword ptr [rsp + 0x30], 0
    mov rax, [rip + D + 0x920]
    mov [rsp + 0x38], rax
    mov [rsp + 0x48], rax
    mov rax, [rip + D + 0x928]
    mov [rsp + 0x40], rax
    lea rcx, [rsp + 0x80]
    lea rdx, [rsp + 0x30]
    call cute_cave_people
    lea rcx, [rsp + 0x130]
    lea rdx, [rsp + 0x80]
    call [rip + D + 0x70]
6:  mov rcx, rsi
    lea rdx, [rsp + 0x130]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
    mov rax, rbx
    add rsp, 0x1c8
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Whether the row looks muted, in place of the function in r11 (type, muted, selected), which never says so for voice channels.
cute_cave_look:
    test byte ptr [rip + D + 0x88], 4
    jnz 1f
    jmp r11
1:  xor eax, eax
    test r8b, r8b
    sete al
    ret

// In place of `cmp byte ptr [rbp + there], 0` in the row, which is followed by "if it's not, there's no button to open
// the chat". May only change rcx, r10 and r11.
cute_cave_chat:
    mov rcx, [rip + D + 0xdd8]
    cmp byte ptr [rbp + rcx], 0
    jne 1f
    test byte ptr [rip + D + 0x88], 8
1:  ret

// Whether the channel in r10 has a page of ours, with nothing around it (`CLOSED` or `BARE`), in r10. Changes only rax.
cute_cave_bare:
    call cute_cave_find
    test r10, r10
    jz 3f
1:  add r10, 8
    cmp word ptr [r10], 0
    jz 2f
    mov al, [r10 + 4]
    and al, 0xfe
    cmp al, 8
    jne 1b
    mov r10d, 1
    ret
2:  xor r10d, r10d
3:  ret

// "No" for those, in place of the function in r11, which says something about the channel in rcx (r10d is 1) or rdx.
cute_cave_no:
    test r10d, r10d
    mov r10, rdx
    cmovnz r10, rcx
    call cute_cave_bare
    test r10, r10
    jnz 1f
    jmp r11
1:  xor eax, eax
    ret

// Makes what's on the right of the header with the function in r11: for those as if no channel (r9, if r8 is 1) were open.
cute_cave_header:
    test r8b, 1
    jz 1f
    mov r10, r9
    mov [rip + D + 0x900], r9
    call cute_cave_bare
    test r10, r10
    jz 1f
    xor r8d, r8d
1:  jmp r11

// Makes the page of friends with the function in r11, and notes that it's open.
cute_cave_home:
    mov qword ptr [rip + D + 0x900], 1
    jmp r11

// Asks the function in r11 whether the favorites are open, and notes what it says.
cute_cave_favorites:
    sub rsp, 0x28
    call r11
    mov [rip + D + 0x8a8], al
    add rsp, 0x28
    ret

// Goes somewhere (rdx) in the workspace (rcx) with the function in r11, or joins the voice channel there or opens a profile
// or a conversation instead if that's wanted. The window and the context are where that one wants them too.
cute_cave_go:
    mov r10, [rip + D + 0xff8]
    test r10, r10
    jz 2f
    mov qword ptr [rip + D + 0xff8], 0
    mov rdx, r10
    cmp dword ptr [rip + D + 0x890], 1
    je 4f
    cmp dword ptr [rip + D + 0x890], 2
    je 5f
    // The server is that of the open channel.
    xor r8d, r8d
    xor r9d, r9d
    jmp [rip + D + 0x908]
2:  mov rax, [rip + D + 0xfe0]
    mov r10, rax
    btr r10, 63
    test r10, r10
    jz 1f
    // A channel (8), and this one.
    cmp dword ptr [rdx], 8
    jne 1f
    cmp [rdx + 0x28], r10
    jne 1f
    mov qword ptr [rip + D + 0xfe0], 0
    mov rdx, r10
    mov r8, [rsp + 0x30]
    test rax, rax
    js 3f
    jmp [rip + D + 0xfe8]
3:  mov r9, r8
    mov r8, [rsp + 0x28]
    jmp [rip + D + 8]
1:  jmp r11
5:  mov dword ptr [rip + D + 0x890], 0
    mov r8, [rsp + 0x30]
    jmp [rip + D + 0x8b0]
    // The small one takes more, so it's called.
4:  mov dword ptr [rip + D + 0x890], 0
    mov rax, [rsp + 0x28]
    mov r10, [rsp + 0x30]
    sub rsp, 0x78
    movups xmm0, [rip + D + 0x894]
    mov dword ptr [rsp + 0x58], 1
    movups [rsp + 0x5c], xmm0
    lea r11, [rsp + 0x58]
    mov [rsp + 0x30], r11
    xor r8d, r8d
    mov r9, [rip + D + 0x888]
    test r9, r9
    setnz r8b
    // No channel, and no point: it's next to something.
    mov qword ptr [rsp + 0x20], 0
    mov qword ptr [rsp + 0x28], 0
    mov qword ptr [rsp + 0x38], 0
    mov qword ptr [rsp + 0x40], 0
    mov [rsp + 0x48], rax
    mov [rsp + 0x50], r10
    call [rip + D + 0x880]
    add rsp, 0x78
    ret
cute_cave_end:
"#
);
extern "C" {
    static cute_cave: u8;
    static cute_cave_name: u8;
    static cute_cave_push: u8;
    static cute_cave_row: u8;
    static cute_cave_text_row: u8;
    static cute_cave_text_line: u8;
    static cute_cave_end_of_row: u8;
    static cute_cave_reason: u8;
    static cute_cave_message: u8;
    static cute_cave_dm: u8;
    static cute_cave_profile: u8;
    static cute_cave_look: u8;
    static cute_cave_server: u8;
    static cute_cave_members: u8;
    static cute_cave_member: u8;
    static cute_cave_height: u8;
    static cute_cave_clock: u8;
    static cute_cave_card: u8;
    static cute_cave_tagged: u8;
    static cute_cave_badges: u8;
    static cute_cave_account: u8;
    static cute_cave_small_name: u8;
    static cute_cave_small_badges: u8;
    static cute_cave_embed: u8;
    static cute_cave_picture: u8;
    static cute_cave_open_picture: u8;
    static cute_cave_reactors: u8;
    static cute_cave_inside: u8;
    static cute_cave_who: u8;
    static cute_cave_panel: u8;
    static cute_cave_friend: u8;
    static cute_cave_kind: u8;
    static cute_cave_chat: u8;
    static cute_cave_no: u8;
    static cute_cave_header: u8;
    static cute_cave_home: u8;
    static cute_cave_favorites: u8;
    static cute_cave_go: u8;
    static cute_cave_end: u8;
    static cute_cave_click: u8;
    static cute_cave_view: u8;
    static cute_cave_draw: u8;
    static cute_cave_tree: u8;
    static cute_cave_nothing: u8;
    static cute_cave_gone: u8;
}
fn addr(p: *const u8) -> usize {
    p as usize
}
/// What gives a box's text the font's digits of the same width: digits(result, box). `says`: what gives a box's text style.
fn digits(pe: &Pe, says: usize) -> Result<usize> {
    let body = |f: usize| -> Result<&[u8]> {
        let (a, b) = pe.function_range(f)?;
        pe.bytes(a, b - a).context("code")
    };
    // mov rsi, rcx; lea rcx, [copy]; mov r8d, 88h; call to copy; ..; mov dword [rax], "tnum"; ..; mov [rdx + 10h], 4; mov dword [rdx + 18h], 1; ..; lea rdx, [copy]; mov rcx, rsi; mov r8, rax; call
    let makes = Regex::new(
        r"(?s-u)^.{10,40}\x48\x89\xce\x48\x8d\x4d(.)\x41\xb8\x88\x00\x00\x00\xe8.*\xc7\x00tnum.*\x48\xc7\x42\x10\x04\x00\x00\x00\xc7\x42\x18\x01\x00\x00\x00.*\x48\x8d\x55(.)\x48\x89\xf1\x49\x89\xc0(\xe8)",
    )?;
    // That one: mov rsi, rcx; ..; mov rcx, rdx; call the text's style; nop; mov rcx, rax; add rax, ..; and in the end, mov [rcx], rax; mov r8d, 88h; mov rcx, rsi
    let sets = Regex::new(r"(?s-u)\x48\x89\xd1(\xe8)....\x90\x48\x89\xc1\x48\x83\xc0.\x48\x89\x45.*\x48\x89\x01\x41\xb8\x88\x00\x00\x00\x48\x89\xf1")?;
    let mut found = vec![];
    for at in pe.code_matches(&Regex::new(r"(?-u)\xc7\x00tnum")?)? {
        let f = pe.function_start(at)?;
        let b = body(f)?;
        let Some(c) = (b.len() < 0x180).then(|| makes.captures(b)).flatten().filter(|c| c[1] == c[2]) else { continue };
        let last = f + c.get(3).unwrap().start();
        let Some(&(_, set)) = calls(pe, last, last + 5).first() else { continue };
        let Some(at) = sets.captures(body(set)?).map(|c| set + c.get(1).unwrap().start()) else { continue };
        if calls(pe, at, at + 5).first().is_some_and(|c| c.1 == says) {
            found.push((pe.callers(f)?.len(), f))
        }
    }
    // The same code for different things; any of them would do.
    Ok(found.into_iter().max().context("not found")?.1)
}
fn code() -> &'static [u8] {
    unsafe { std::slice::from_raw_parts(&raw const cute_cave, addr(&raw const cute_cave_end) - addr(&raw const cute_cave)) }
}

/// What makes the right of the header, and where that's called.
fn toolbar(pe: &Pe) -> Result<(usize, usize)> {
    // It makes these buttons, each with a function of its own.
    let makers = |id: &[u8]| -> Result<Vec<usize>> {
        let mut v = vec![];
        for f in pe.users_of(id)? {
            for c in pe.callers(f)? {
                v.push(pe.function_start(c)?)
            }
        }
        Ok(v)
    };
    let members = makers(b"tb-members-host")?;
    let mut all: Vec<usize> = makers(b"tb-pins-host")?.into_iter().filter(|f| members.contains(f)).collect();
    all.sort_unstable();
    all.dedup();
    let [make] = all[..] else { bail!("{WHAT}: found {} toolbars", all.len()) };
    let [at] = pe.callers(make)?[..] else { bail!("{WHAT}: the toolbar looks different") };
    Ok((make, at))
}
/// Our code that runs instead of a function of Discord's.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
enum With {
    Name,
    Row,
    EndOfRow,
    TextRow,
    TextLine,
    Reason,
    Message,
    Dm,
    Profile,
    Look,
    Clock,
    Card,
    Tagged,
    Badges,
    Account,
    SmallName,
    SmallBadges,
    Embed,
    Picture,
    OpenPicture,
    Panel,
    Friend,
    Kind,
    Chat,
    No,
    Header,
    Home,
    Favorites,
    Go,
    Inside,
    Members,
    Member,
}
/// A call that goes through our code.
#[derive(serde::Serialize, serde::Deserialize)]
struct Call {
    at: usize,
    old: Vec<u8>,
    to: usize,
    with: With,
    place: u8,
}
/// What was found in Discord: its functions by their place in the data page, plain values for there, the function
/// that puts a child into a box (its address and first bytes), the one for servers' tooltips, what decides that
/// people in voice channels without anything to show have no card, and the calls to change.
#[derive(serde::Serialize, serde::Deserialize, Default)]
pub struct Cave {
    functions: Vec<(usize, usize)>,
    values: Vec<(usize, u64)>,
    push: Option<(usize, Vec<u8>)>,
    server: Option<(usize, Vec<u8>)>,
    height: Option<(usize, Vec<u8>)>,
    bare: Option<(usize, Vec<u8>)>,
    calls: Vec<Call>,
    numbers: HashMap<String, u16>,
    pub shapes: Option<Shapes>,
}

const SPACING: usize = 0x60;
/// How much room there is next to each other above the list of members: that's 264 wide, with 1em on both sides.
const LISTED: f32 = 232.;
/// What makes typing dots for text channels.
const DOTS: usize = 0x910;

/// A name with a tag gets a line of its own on profiles: a new box, its id, flex (mov byte [rax + ..], 1), items-start (2),
/// may shrink (mov qword [rax + ..], 0), .., gap (mov [rax + ..], rcx twice), .., and the name put into it.
/// Where that is, what puts something into a box, and [new, flex, start, shrink, gap]; each takes a box and returns it.
pub fn lines(pe: &Pe) -> Result<Vec<(usize, usize, [usize; 5])>> {
    let has = |f: usize, re: &str| -> Result<bool> {
        let (a, b) = pe.function_range(f)?;
        let re = Regex::new(re)?;
        Ok(b - a < 0x100 && pe.bytes(a, b - a).is_some_and(|b| re.is_match(b)))
    };
    let mut found = vec![];
    for tagged in pe.users_of(b"profile-card-name-tagged")? {
        let (a, b) = pe.function_range(tagged)?;
        let c: Vec<usize> = calls(pe, a, b).into_iter().map(|c| c.1).collect();
        let [new, _, flex, center, shrink, _, _, gap, _, add, ..] = c[..] else { continue };
        if !has(flex, r"(?s-u)\xc6\x80..\x00\x00\x01")?
            || !has(center, r"(?s-u)\xc6\x80..\x00\x00\x02")?
            || !has(shrink, r"(?s-u)\x48\xc7\x80..\x00\x00\x00\x00\x00\x00")?
            || !has(gap, r"(?s-u)\x48\xc1\xe1\x20\x48\x89\x88..\x00\x00\x48\x89\x88..\x00\x00")?
        {
            continue;
        }
        found.push((tagged, add, [new, flex, center, shrink, gap]));
    }
    Ok(found)
}
/// What centers the things in a line (mov byte [rax + ..], 4), for a box that `start` would put at the top (2): the same code otherwise.
/// Discord's order is Start End FlexStart FlexEnd Center Baseline Stretch.
pub fn centered(pe: &Pe, start: usize) -> Result<usize> {
    let (a, b) = pe.function_range(start)?;
    let d = pe.bytes(a, b - a).context("code")?;
    let [(at, to)] = calls(pe, a, b)[..] else { bail!("{WHAT}: style looks different") };
    let two = Regex::new(r"(?s-u)\xc6\x80..\x00\x00\x02")?.find(d).context("icons next to names: style looks different")?.end() - 1;
    let re: String = d
        .iter()
        .enumerate()
        .map(|(i, x)| if (at - a + 1..at - a + 5).contains(&i) { ".".into() } else { format!(r"\x{:02x}", if i == two { 4 } else { *x }) })
        .collect();
    pe.code_matches(&Regex::new(&format!("(?s-u){re}"))?)?
        .into_iter()
        .find(|f| calls(pe, *f, f + b - a).first().is_some_and(|c| c.1 == to))
        .context("icons next to names: centered lines not found")
}
/// What a function that changes one byte of how a box looks writes, and where: mov byte [rax + ..], ..
fn style(pe: &Pe, f: usize) -> Result<(i32, u8)> {
    let (a, b) = pe.function_range(f)?;
    let m = Regex::new(r"(?s-u)\x90\xc6\x80(..\x00\x00)(.)")?;
    let v: Vec<_> = m.captures_iter(pe.bytes(a, b - a).context("code")?).map(|m| (int(&m[1]), m[2][0])).collect();
    let [x] = v[..] else { bail!("{WHAT}: style looks different") };
    Ok(x)
}
/// One like `f` that writes something else somewhere else. There's one for each part of Discord that uses it, all with the same code.
fn styled(pe: &Pe, f: usize, at: i32, to: u8) -> Result<usize> {
    let (a, b) = pe.function_range(f)?;
    let (d, was) = (pe.bytes(a, b - a).context("code")?, style(pe, f)?);
    let [(c, _)] = calls(pe, a, b)[..] else { bail!("{WHAT}: style looks different") };
    let part = [&[0xc6, 0x80][..], &was.0.to_le_bytes(), &[was.1]].concat();
    let i = memchr::memmem::find(d, &part).context("icons next to names: style looks different")?;
    let mut new = d.to_vec();
    new[i + 2..i + 6].copy_from_slice(&at.to_le_bytes());
    new[i + 6] = to;
    let re: String = new.iter().enumerate().map(|(i, x)| if (c - a + 1..c - a + 5).contains(&i) { ".".into() } else { format!(r"\x{x:02x}") }).collect();
    // What finds the look of a box, without where its calls go.
    let finds = |f: usize| -> Option<(Vec<u8>, Vec<usize>)> {
        let (_, t) = *calls(pe, f, f + b - a).first()?;
        let (x, y) = pe.function_range(t).ok()?;
        let (mut d, c) = (pe.bytes(x, y - x)?.to_vec(), calls(pe, x, y));
        for (at, _) in &c {
            d[at - x + 1..at - x + 5].fill(0)
        }
        Some((d, c.first().map(|c| c.1).into_iter().collect()))
    };
    let like = finds(f).context("icons next to names: style looks different")?;
    pe.code_matches(&Regex::new(&format!("(?s-u){re}"))?)?
        .into_iter()
        .find(|f| finds(*f).is_some_and(|x| x == like))
        .context("icons next to names: a style not found")
}
fn int(b: &[u8]) -> i32 {
    i32::from_le_bytes(b.try_into().unwrap())
}
/// What makes a row in the list of friends: where it is, and its code.
fn friend(pe: &Pe) -> Result<(usize, &[u8])> {
    let buttons = pe.users_of(b"fa-msg")?;
    let [f] = pe.users_of(b"friend-row-name")?.into_iter().filter(|f| buttons.contains(f)).collect::<Vec<_>>()[..] else {
        bail!("{WHAT}: the list of friends not found")
    };
    let (a, b) = pe.function_range(f)?;
    Ok((a, pe.bytes(a, b - a).context("code")?))
}
/// Where the function around `at` keeps the app, from rbp: what it gives to the one that returns the theme, before `at`.
fn app(pe: &Pe, at: usize, theme: usize) -> Result<Option<i32>> {
    let (a, b) = pe.function_range(at)?;
    let d = pe.bytes(a, b - a).context("code")?;
    // mov rcx, [rbp + app]; maybe mov byte [rbp + ..], ..; mov bl, 1; call
    let gives = Regex::new(r"(?s-u)\x48\x8b\x8d(....)(?:\xb3\x01|\xc6\x85.....|\x40?\x88[\x85-\xbd]....)*(\xe8)....\x90?")?;
    let mut n: Vec<i32> = gives
        .captures_iter(d)
        .filter(|m| {
            let c = a + m.get(2).unwrap().start();
            c < at && calls(pe, c, c + 5).first().is_some_and(|c| c.1 == theme)
        })
        .map(|m| int(&m[1]))
        .collect();
    n.sort();
    n.dedup();
    let [app] = n[..] else { return Ok(None) };
    // Nothing else may ever be there: at most one mov [rbp + app], .. and nobody gets its address.
    let to = app.to_le_bytes();
    let uses = |op: &dyn Fn(&[u8]) -> bool| memchr::memmem::find_iter(d, &to).filter(|i| *i > 3 && d[i - 1] & 0xc7 == 0x85 && op(&d[i - 3..i - 1])).count();
    let (stores, addresses) =
        (uses(&|o| matches!(o, [0x48 | 0x4c, 0x89])), uses(&|o| o[1] == 0x8d || o[0] == 0x0f && matches!(o[1], 0x11 | 0x29) || o[1] == 0xc7));
    Ok((app > 0 && stores <= 1 && addresses == 0).then_some(app))
}
/// The only match in the code.
fn only(pe: &Pe, re: &str, what: &str) -> Result<usize> {
    let v = pe.code_matches(&Regex::new(re)?)?;
    let [at] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
    Ok(at)
}
/// The `call`s in some code: where, and to what.
fn calls(pe: &Pe, from: usize, to: usize) -> Vec<(usize, usize)> {
    let d = pe.bytes(from, to - from).unwrap_or_default();
    memchr::memchr_iter(0xe8, d)
        .filter_map(|i| {
            let t = usize::try_from((from + i + 5) as i64 + i32::from_le_bytes(d.get(i + 1..i + 5)?.try_into().ok()?) as i64).ok()?;
            // Small functions aren't in the exception directory, but they aren't inside another one.
            let (a, b) = pe.function_range(t).ok()?;
            (a == t || t >= b && pe.is_code(t).unwrap_or(false)).then_some((from + i, t))
        })
        .collect()
}
/// Discord's way to say something, from what its own code calls most often after a function.
fn usual(pe: &Pe, after: &[usize], fits: &dyn Fn(usize) -> bool) -> Option<usize> {
    let mut n: HashMap<usize, usize> = HashMap::new();
    for c in after {
        if let Some((_, t)) = calls(pe, c + 5, c + 85).first() {
            if fits(*t) {
                *n.entry(*t).or_default() += 1
            }
        }
    }
    n.into_iter().max_by_key(|n| n.1).filter(|n| n.1 > 20).map(|n| n.0)
}
fn call(pe: &Pe, at: usize, to: usize, with: With, place: u8) -> Result<Call> {
    Ok(Call { at, old: pe.bytes(at, 5).context("code")?.into(), to, with, place })
}

/// Where a channel's row gets its end (the row has a part for buttons, made by a function of its own), that function, and the row's.
fn channel_row(pe: &Pe) -> Result<(usize, usize, usize)> {
    let rows = pe.users_of(b"sidebar-channel")?;
    let mut ends = vec![];
    for f in pe.users_of(b"ch-actions")? {
        for c in pe.callers(f)? {
            let r = pe.function_start(c)?;
            if rows.contains(&r) {
                ends.push((c, f, r))
            }
        }
    }
    let [x] = ends[..] else { bail!("{WHAT}: found {} channel rows", ends.len()) };
    Ok(x)
}

impl Cave {
    /// Functions to build a line of things with, as Discord's own code does it.
    pub fn tools(&mut self, pe: &Pe) -> Result<()> {
        // A plain box is what the rows make most, and what follows gives it its style.
        let row = channel_row(pe)?.2;
        let (a, b) = pe.function_range(row)?;
        let located = Regex::new(r"(?s-u)\x48\x8d\x15....\x48[\x8d\x89].{1,7}?\xe8")?;
        let mut n: HashMap<usize, usize> = HashMap::new();
        for m in located.find_iter(pe.bytes(a, b - a).context("code")?) {
            if let Some((_, t)) = calls(pe, a + m.end() - 1, a + m.end() + 4).first() {
                *n.entry(*t).or_default() += 1
            }
        }
        let new = n.into_iter().max_by_key(|n| n.1).filter(|n| n.1 > 5).context("icons next to names: boxes not found")?.0;
        let after = pe.callers(new)?;
        let flex = usual(pe, &after, &|_| true).context("icons next to names: style not found")?;
        // mov byte [rax + align], 4
        let four = Regex::new(r"(?s-u)\xc6\x80....\x04")?;
        let sets = |t: usize| pe.function_range(t).ok().and_then(|r| pe.bytes(r.0, (r.1 - r.0).min(0x60))).is_some_and(|b| four.is_match(b));
        let after = pe.callers(flex)?;
        let center = usual(pe, &after, &sets).context("icons next to names: style not found")?;
        let after = pe.callers(center)?;
        let spacing = usual(pe, &after, &|t| !sets(t)).context("icons next to names: style not found")?;
        let after: Vec<usize> = after.into_iter().filter_map(|c| calls(pe, c + 5, c + 85).first().filter(|x| x.1 == spacing).map(|x| x.0)).collect();
        let gap = usual(pe, &after, &|_| true).context("icons next to names: style not found")?;
        self.functions.extend([(0x48, new), (0x50, flex), (0x58, center), (SPACING, spacing), (0x68, gap)]);
        Ok(())
    }

    /// Typing dots at the end of the rows of channels.
    pub fn dots(&mut self, pe: &Pe) -> Result<()> {
        // "fw-typing" are the dots in the list of friends: made, then put into a box.
        let id = pe.find_rdata(b"fw-typing")?;
        let [(site, _)] = pe.lea_refs_any(id)?[..] else { bail!("{WHAT}: typing dots not found") };
        let c = calls(pe, site, site + 0x60);
        let [(_, new), (_, add), ..] = c[..] else { bail!("{WHAT}: typing dots not found") };
        // mov dword [rsi + size], 3.2
        let d = pe.bytes(site, 0x60).context("code")?;
        let size = memchr::memmem::find(d, &3.2f32.to_le_bytes())
            .filter(|i| d[i - 3..i - 1] == [0xc7, 0x46])
            .map(|i| d[i - 1])
            .context("icons next to names: size of the typing dots not found")?;
        let (a, b) = pe.function_range(add)?;
        let c = calls(pe, a, b);
        let [(_, dots), (_, child), ..] = c[..] else { bail!("{WHAT}: typing dots not found") };
        if !self.values.iter().any(|v| v.0 == 0xd8) {
            bail!("{WHAT}: a channel's id not found")
        }
        // Of what makes icons, one is used by far the most.
        let mut icons = pe.users_of(b"leyline::hosted::icon::Icon")?.into_iter().map(|f| Ok((pe.callers(f)?.len(), f))).collect::<Result<Vec<_>>>()?;
        icons.sort();
        let icon = icons.pop().filter(|i| i.0 > 50 && icons.last().is_none_or(|j| j.0 * 10 < i.0)).context("icons next to names: icon function not found")?.1;
        let functions = [(0x30, new), (0x38, dots), (0x70, child), (0xf0, icon)];
        let (end, end_fn, row) = channel_row(pe)?;
        // lea rax, [rcx + slot]; mov [rbp - 8], rax; cmp qword [rcx + slot], 0
        let slot = Regex::new(r"(?s-u)\x48\x8d\x81(....)\x48\x89\x45.\x48\x83\xb9....\x00")?;
        let (a, b) = pe.function_range(end_fn)?;
        let mut slots: Vec<(u32, usize)> = calls(pe, a, b)
            .into_iter()
            .filter_map(|(_, t)| {
                let (a, b) = pe.function_range(t).ok().filter(|r| r.1 - r.0 < 0xc0)?;
                Some((u32::from_le_bytes(slot.captures(pe.bytes(a, b - a)?)?[1].try_into().ok()?), calls(pe, a, b).first()?.1))
            })
            .collect();
        // There is one for buttons too; the one that takes a plain box is used by far the most.
        slots.sort_by_cached_key(|s| pe.callers(s.1).map_or(0, |c| c.len()));
        let Some(&(slot, any)) = slots.last() else { bail!("{WHAT}: end of a channel's row not found") };
        let mut c = vec![call(pe, end, end_fn, With::EndOfRow, 0)?];
        for at in pe.callers(row)? {
            c.push(call(pe, at, row, With::Row, 0)?)
        }
        self.functions.extend(functions);
        self.functions.push((0x78, any));
        self.values.extend([(0x40, size as u64), (0x80, slot as u64)]);
        self.calls.extend(c);
        Ok(())
    }

    /// The rows of text channels, which are made in another way than those of voice channels.
    pub fn text_rows(&mut self, pe: &Pe) -> Result<()> {
        let one = |v: Vec<usize>, what: &str| -> Result<usize> {
            let [x] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
            Ok(x)
        };
        let slop = pe.users_of(b"row-slop")?;
        let row = one(pe.users_of(b"sidebar-channel")?.into_iter().filter(|f| slop.contains(f)).collect(), "rows of text channels")?;
        let (a, b) = pe.function_range(row)?;
        let inside = calls(pe, a, b);
        // The row calls what makes that line, and that calls what makes the icon.
        let mut found = vec![];
        for icon in pe.users_of(b"DESKTOP_CHANNEL_ICON_A11Y_LABEL")? {
            for c in pe.callers(icon)? {
                let f = pe.function_start(c)?;
                if inside.iter().any(|c| c.1 == f) {
                    found.push((icon, f))
                }
            }
        }
        found.dedup();
        let [(icon, line)] = found[..] else { bail!("{WHAT}: found {} lines with an icon and a name", found.len()) };
        // Where things are in what the row is made from.
        let place = |f: usize, re: &str, what: &str| -> Result<u64> {
            let (a, b) = pe.function_range(f)?;
            let m = Regex::new(re)?;
            let m = m.captures(pe.bytes(a, b - a).context("code")?).with_context(|| format!("{WHAT}: a channel's {what} not found"))?;
            Ok(u32::from_le_bytes(m[1].try_into()?) as u64)
        };
        // mov rbx, rcx; mov rax, [rcx + id]
        let id = place(row, r"(?s-u)\x48\x89\xcb\x48\x8b\x81(..\x00\x00)", "id")?;
        // movzx eax, word [rdi + icon]; mov dword [..], 0
        let number = place(icon, r"(?s-u)\x0f\xb7\x87(..\x00\x00)\xc7\x45.\x00\x00\x00\x00", "icon")?;
        // mov dl, [rbx + muted]; mov byte [..], 1; mov [..], rcx; mov [..], dl; call: whether it's shown as muted
        let muted = place(row, r"(?s-u)\x8a\x93(..\x00\x00)\xc6\x85....\x01\x48\x89\x8d....\x88\x95....\xe8", "look")?;
        let mut c = vec![];
        for at in pe.callers(row)? {
            c.push(call(pe, at, row, With::TextRow, 0)?)
        }
        for at in inside.iter().filter(|c| c.1 == line) {
            c.push(call(pe, at.0, line, With::TextLine, 0)?)
        }
        self.values.extend([(0xd8, id), (0xe0, number), (0xe8, muted)]);
        // mov al, [rbx + invite]; mov dl, [rbx + edit]; mov [..], al; mov [..], dl; or al, dl. Without it hidden channels only keep their buttons.
        let buttons = Regex::new(r"(?s-u)\x8a\x83(..\x00\x00)\x8a\x93(..\x00\x00)\x88\x85....\x88\x95....\x08\xd0")?;
        let (a, b) = pe.function_range(row)?;
        let v: Vec<[u32; 2]> =
            buttons.captures_iter(pe.bytes(a, b - a).context("code")?).map(|m| [1, 2].map(|i| u32::from_le_bytes(m[i].try_into().unwrap()))).collect();
        if let [[invite, edit]] = v[..] {
            if edit == invite + 1 {
                self.values.push((0x1100, invite as u64))
            }
        }
        self.calls.extend(c);
        Ok(())
    }

    /// Typing dots in the rows of text channels: a box with dots that Discord has for its own rows.
    pub fn text_dots(&mut self, pe: &Pe) -> Result<()> {
        let push = self.push.as_ref().context("icons next to names: adding a child not found")?.0;
        let line = self.calls.iter().find(|c| matches!(c.with, With::TextLine)).context("icons next to names: rows of text channels not found")?.to;
        // Where it says who's typing under a chat, too. It keeps opacity, size, colour (rgba) and key in that order.
        let made = Regex::new(r"(?s-u)\x0f\x28\xf3\x0f\x28\xfa\x89\xd6\x48\x89\xcf")?;
        let has = pe.users_of(b"typing-dots")?;
        let mut dots = vec![];
        for f in pe.users_of(b"typing-users-dots")? {
            let (a, b) = pe.function_range(f)?;
            dots.extend(calls(pe, a, b).into_iter().map(|c| c.1).filter(|t| has.contains(t)))
        }
        dots.sort();
        dots.dedup();
        dots.retain(|f| pe.bytes(*f, 0x50).is_some_and(|b| made.is_match(b)));
        let [dots] = dots[..] else { bail!("{WHAT}: found {} typing dots for text channels", dots.len()) };
        // The line adds its icon, name and what's after it with a function that wraps the box as a child of kind 0 and adds it.
        let wraps = Regex::new(r"(?s-u)\xc7\x02\x00\x00\x00\x00\x48\x89\x72\x08")?;
        let (a, b) = pe.function_range(line)?;
        let mut n: HashMap<usize, usize> = HashMap::new();
        for (_, t) in calls(pe, a, b) {
            *n.entry(t).or_default() += 1
        }
        let add: Vec<usize> = n
            .into_iter()
            .filter(|n| n.1 > 1)
            .map(|n| n.0)
            .filter(|t| {
                pe.function_range(*t)
                    .is_ok_and(|(a, b)| b - a < 0x100 && calls(pe, a, b).iter().any(|c| c.1 == push) && pe.bytes(a, b - a).is_some_and(|b| wraps.is_match(b)))
            })
            .collect();
        let [add] = add[..] else { bail!("{WHAT}: found {} functions that add a box", add.len()) };
        self.functions.extend([(DOTS, dots), (0x918, add)]);
        Ok(())
    }

    /// Whether a voice channel looks muted: the same as for text channels, but Discord always leaves them bright.
    pub fn looks(&mut self, pe: &Pe) -> Result<()> {
        let row = channel_row(pe)?.2;
        if !self.calls.iter().any(|c| matches!(c.with, With::Row) && c.to == row) {
            bail!("{WHAT}: rows of voice channels not found")
        }
        // xor dl, 1; or dl, r8b; je; xor eax, eax; jmp; mov al, 1; cmp cx, 14; ja; mov eax, the types that can; shr eax, cl; and al, 1; ret
        let look = Regex::new(r"(?s-u)^\x80\xf2\x01\x44\x08\xc2\x74.\x31\xc0\xeb.\xb0\x01\x66\x83\xf9\x0e\x77.\xb8..\x00\x00\xd3\xe8\x24\x01\xc3")?;
        let (a, b) = pe.function_range(row)?;
        let v: Vec<_> = calls(pe, a, b).into_iter().filter(|c| pe.bytes(c.1, 30).is_some_and(|b| look.is_match(b))).collect();
        let [(at, to)] = v[..] else { bail!("{WHAT}: found {} looks of voice channels", v.len()) };
        self.calls.push(call(pe, at, to, With::Look, 0)?);
        Ok(())
    }

    /// Next to who wrote a message: Discord makes a line with role icons and the like there, if there is a reason to.
    pub fn messages(&mut self, pe: &Pe) -> Result<()> {
        if !self.functions.iter().any(|f| f.0 == 0xf0) {
            bail!("{WHAT}: how to add icons not found")
        }
        let small = |b: &[u8]| -> Result<u64> {
            Ok(match b.len() {
                1 => b[0] as u64,
                _ => u32::from_le_bytes(b.try_into()?) as u64,
            })
        };
        // The line: what calls the maker of role icons, and adds each of the things in it with the same function.
        // mov rbx, rdx: what it's made from; mov r8, [rbx + message]; add r8, header, for the role icon.
        let message = Regex::new(r"(?s-u)\x4c\x8b\x43(.)\x49\x83\xc0(.)")?;
        let mut lines = vec![];
        for role in pe.users_of(b"author-role-icon")? {
            for c in pe.callers(role)? {
                let (a, b) = pe.function_range(pe.function_start(c)?)?;
                let d = pe.bytes(a, b - a).context("code")?;
                let Some(m) = message
                    .captures(&d[(c - a).saturating_sub(0x30)..c - a])
                    .filter(|_| memchr::memmem::find(&d[..0x40.min(d.len())], &[0x48, 0x89, 0xd3]).is_some())
                else {
                    continue;
                };
                let inside = calls(pe, a, b);
                let mut n: HashMap<usize, usize> = HashMap::new();
                for (_, t) in &inside {
                    *n.entry(*t).or_default() += 1
                }
                if let Some((add, _)) = n.into_iter().max_by_key(|n| n.1).filter(|n| n.1 > 4) {
                    lines.push((role, small(&m[1])?, small(&m[2])?, inside.iter().find(|c| c.1 == add).context("code")?.0, add))
                }
            }
        }
        let [(role, message, header, first, add)] = lines[..] else { bail!("{WHAT}: found {} lines with a role icon", lines.len()) };
        // mov rcx, [r15 + author]; mov r8, [rcx + id], for the picture of the role.
        let (a, b) = pe.function_range(role)?;
        let who = Regex::new(r"(?s-u)\x49\x8b\x8f(..\x00\x00)\x4c\x8b\x41(.)\x4c\x89\xe1")?;
        let m = who.captures(pe.bytes(a, b - a).context("code")?).context("icons next to names: a message's author not found")?;
        let (author, id) = (small(&m[1])?, small(&m[2])?);
        // or dl, [rbp + ..]; cmp dl, 1; mov [rbp + ..], r15; jne: whether that line is made at all. Then the message goes there:
        // lock inc [r12], and mov [rcx + message], r12.
        let v: Vec<usize> = pe.code_matches(&Regex::new(r"(?s-u)\x0a\x95....\x80\xfa\x01\x4c\x89\xbd....\x75")?)?;
        let [reason] = v[..] else { bail!("{WHAT}: found {} reasons for a message's line", v.len()) };
        let d = pe.bytes(reason, 0x140).context("code")?;
        let takes = [0x4c, 0x89, 0x61, message as u8];
        if memchr::memmem::find(d, &[0xf0, 0x49, 0xff, 0x04, 0x24]).is_none() || memchr::memmem::find(d, &takes).is_none() {
            bail!("{WHAT}: a message's line looks different")
        }
        // The same author, from there.
        let (a, b) = pe.function_range(reason)?;
        let mut same = vec![0x49, 0x8b, 0x84, 0x24];
        same.extend(((header + author) as u32).to_le_bytes());
        if memchr::memmem::find(pe.bytes(a, b - a).context("code")?, &same).is_none() {
            bail!("{WHAT}: a message's author looks different")
        }
        self.values.extend([
            (0x930, message),
            (0x938, header + author),
            (0x940, id),
            (0x948, u32::from_le_bytes(d[2..6].try_into()?) as u64),
            (0x950, header + author),
        ]);
        self.calls.push(Call { at: reason, old: d[..6].into(), to: 0, with: With::Reason, place: 0 });
        self.calls.push(call(pe, first, add, With::Message, 0)?);
        Ok(())
    }
    /// Next to the names in the list of direct messages.
    pub fn dms(&mut self, pe: &Pe) -> Result<()> {
        let child = self.functions.iter().find(|f| f.0 == 0x70).context("icons next to names: how to add icons not found")?.1;
        let frames = pe.users_of(b"dm-row-frame")?;
        let rows: Vec<usize> = pe.users_of(b"dm-tag")?.into_iter().filter(|f| frames.contains(f)).collect();
        let [row] = rows[..] else { bail!("{WHAT}: found {} rows of direct messages", rows.len()) };
        let (a, b) = pe.function_range(row)?;
        let d = pe.bytes(a, b - a).context("code")?;
        // call: the name into its line; nop; mov rax, [rbp + from]; cmp byte [rax + ..], 2: whether the name gets something behind it.
        let line = Regex::new(r"(?s-u)\xe8....\x90\x48\x8b\x85(....)\x80\xb8....\x02\x48\x8d\x85....\x0f\x95\x00")?;
        let v: Vec<_> = line.captures_iter(d).collect();
        let [m] = &v[..] else { bail!("{WHAT}: found {} lines with a direct message's name", v.len()) };
        let at = a + m.get(0).context("code")?.start();
        let to = calls(pe, at, at + 5).first().context("icons next to names: line of a direct message not found")?.1;
        let (x, y) = pe.function_range(to)?;
        if y - x > 0x100 || !calls(pe, x, y).iter().any(|c| c.1 == child) {
            bail!("{WHAT}: line of a direct message looks different")
        }
        // mov rax, [rbp + from]; mov r12, [rax]; mov rcx, [rax + 8]; mov [rbp + who], rcx. With r12 it decides if there is somebody,
        // and gives `who` to what makes the avatar: mov rdx, [rbp + who]; xor r8d, r8d; call.
        let from = &m[1];
        let who = Regex::new(r"(?s-u)\x48\x8b\x85(....)\x4c\x8b\x20\x48\x8b\x48\x08\x48\x89\x8d(....)")?;
        let who = who.captures(d).filter(|w| &w[1] == from).context("icons next to names: whom a direct message is with not found")?;
        let avatar: Vec<u8> = [&[0x48, 0x8b, 0x95], &who[2], &[0x45, 0x31, 0xc0, 0xe8]].concat();
        if memchr::memmem::find(d, &avatar).is_none() || memchr::memmem::find(d, &[0x4d, 0x85, 0xe4]).is_none() {
            bail!("{WHAT}: whom a direct message is with looks different")
        }
        self.values.push((0x958, u32::from_le_bytes(from.try_into()?) as u64));
        self.calls.push(call(pe, at, to, With::Dm, 0)?);
        Ok(())
    }
    /// Next to the name on profiles.
    pub fn profiles(&mut self, pe: &Pe) -> Result<()> {
        let push = self.push.as_ref().context("icons next to names: adding a child not found")?.0;
        if !self.functions.iter().any(|f| f.0 == SPACING) {
            bail!("{WHAT}: how to add icons not found")
        }
        let names = pe.users_of(b"profile-name")?;
        let mut found = vec![];
        for (tagged, add, [new, flex, center, shrink, gap]) in lines(pe)? {
            let (x, y) = pe.function_range(add)?;
            if !calls(pe, x, y).iter().any(|c| c.1 == push) {
                continue;
            }
            for at in pe.callers(tagged)? {
                let f = pe.function_start(at)?;
                if names.contains(&f) {
                    found.push((f, at, add, [new, flex, center, shrink, gap]))
                }
            }
        }
        let [(card, tagged, add, [new, flex, center, shrink, gap])] = found[..] else { bail!("{WHAT}: found {} profile names", found.len()) };
        // The last time something is put into a box before that: mov rcx, rdi; mov rdx, rax; call; nop; mov r14, rax.
        let (a, b) = pe.function_range(card)?;
        let at = calls(pe, a, tagged).into_iter().rfind(|c| c.1 == add).context("icons next to names: a profile's name not found")?.0;
        let around = pe.bytes(at - 6, 15).context("code")?;
        if around[..6] != [0x48, 0x89, 0xf9, 0x48, 0x89, 0xc2] || around[11..] != [0x90, 0x49, 0x89, 0xc6] {
            bail!("{WHAT}: a profile's name looks different")
        }
        let d = pe.bytes(a, b - a).context("code")?;
        // mov rsi, rcx: what it's made from; mov rax, [rsi + id]; mov byte [rbp + ..], 24: the text "profile-card-name-{id}",
        // which has lea rax, [rsi + id] too.
        let id = Regex::new(r"(?s-u)\x48\x8b\x86(..\x00\x00)\xc6\x45.\x18")?;
        let id = &id.captures(&d[..at - a]).context("icons next to names: whose profile it is not found")?[1];
        let text = [&[0x48, 0x8d, 0x86], id].concat();
        if memchr::memmem::find(&d[..0x80], &[0x48, 0x89, 0xce]).is_none() || memchr::memmem::find(&d[..at - a], &text).is_none() {
            bail!("{WHAT}: whose profile it is looks different")
        }
        self.functions.extend([(0x960, new), (0x968, flex), (0x970, centered(pe, center)?), (0x978, shrink), (0x980, gap)]);
        self.values.push((0x988, u32::from_le_bytes(id.try_into()?) as u64));
        self.calls.push(call(pe, at, add, With::Profile, 0)?);
        Ok(())
    }
    /// What's before the badges on profiles.
    pub fn badges(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: badges on profiles look different";
        // The name's function has whose profile it is.
        let name = self.calls.iter().find(|c| matches!(c.with, With::Profile)).context("icons next to names: profiles not found")?.at;
        let (card, end) = pe.function_range(name)?;
        let d = pe.bytes(card, end - card).context("code")?;
        let one = |re: &str, d: &[u8]| -> Result<usize> {
            let re = Regex::new(re)?;
            let mut m = re.find_iter(d).map(|m| m.end());
            let (Some(at), None) = (m.next(), m.next()) else { bail!(LOOKS) };
            Ok(at)
        };
        // rdx is a list {room, start, length} or -1. Joined with the one before: [start, start, room, end] of both; lea rcx, [..]; call
        let join = card
            + one(
                r"(?s-u)\x48\x8b\x02\x48\x83\xf8\xff\x0f\x94\x85....\x74.\x48\x8b\x4a\x08\x48\x8b\x52\x10\x4c\x8b\x85....\x4c\x8b\x8d....\x4c\x8b\x95....\x4f\x8d\x14\xd1\x4c\x8d\x1c\xd1\x48\x8d\x55.\x4c\x89\x0a\x4c\x89\x4a\x08\x4c\x89\x42\x10\x4c\x89\x52\x18\x48\x89\x4a\x20\x48\x89\x4a\x28\x48\x89\x42\x30\x4c\x89\x5a\x38\x48\x8d\x8d....\xe8",
                d,
            )?
            - 1;
        // Something is put into such a list: cmp r15, room; jne; lea rcx, [list]; call grow; nop; mov rax, start; mov [rax + r15 * 8], rdi; inc r15
        let grow = Regex::new(r"(?s-u)\x4c\x3b\xbd....\x75\x0d\x48\x8d\x8d....(\xe8)....\x90\x48\x8b\x85....\x4a\x89\x3c\xf8\x49\xff\xc7")?;
        let mut grow: Vec<usize> = grow
            .captures_iter(d)
            .filter_map(|m| {
                let at = card + m.get(1)?.start();
                Some(calls(pe, at, at + 5).first()?.1)
            })
            .collect();
        grow.dedup();
        let [grow] = grow[..] else { bail!(LOOKS) };
        // The list: {1, tag or 0, .., .., .., badges or 0}, in what has the tag. What makes it from that calls what makes the badges.
        let [tags] = pe.users_of(b"fp-card-tag")?[..] else { bail!(LOOKS) };
        let (a, b) = pe.function_range(tags)?;
        let made = a
            + one(
                r"(?s-u)\x48\xc7\x02\x01\x00\x00\x00\x48\x89\x42\x08\x4c\x89\x4a\x10\x48\x89\x4a\x18\x48\x89\x7a\x20\x4c\x89\x52\x28(?:\x44\x88\x85....|\x88\x9d....|\xc6\x85....[\x00\x01]){0,6}\x48\x8d\x4d.\xe8",
                pe.bytes(a, b - a).context("code")?,
            )?
            - 1;
        let to = |at: usize| Some(calls(pe, at, at + 5).first()?.1);
        let (join_fn, made_fn) = (to(join).context(LOOKS)?, to(made).context(LOOKS)?);
        let (a, b) = pe.function_range(made_fn)?;
        let badges = pe.users_of(b"full-profile-badges")?;
        if !calls(pe, a, b).iter().any(|c| badges.contains(&c.1)) {
            bail!(LOOKS)
        }
        let two = [call(pe, made, made_fn, With::Tagged, 0)?, call(pe, join, join_fn, With::Badges, 0)?];
        self.functions.push((0xf8, grow));
        self.calls.extend(two);
        Ok(())
    }
    /// Your platforms in the popout over your panel.
    pub fn account(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: the popout over your panel looks different";
        const ID: &[u8] = b"account-popout-badges";
        self.lines()?;
        let [f] = pe.users_of(ID)?[..] else { bail!(LOOKS) };
        let (a, b) = pe.function_range(f)?;
        let d = pe.bytes(a, b - a).context("code")?;
        // mov rcx, rsi: the box; mov rdx, rbx: your username; call; nop; mov rsi, rax; mov [rbp + ..], rax; cmp qword [r14 + badges], -1; je;
        // .. the length of the id; lea r9, [id]; call what makes the badges.
        let re = Regex::new(
            r"(?s-u)\x48\x89\xf1\x48\x89\xda(\xe8)....\x90\x48\x89\xc6\x48\x89\x85....\x49\x83\x7e.\xff\x0f\x84.{4,64}?\x48\xc7\x44\x24\x20\x15\x00\x00\x00.{0,8}?\x4c\x8d\x0d(....)\xe8",
        )?;
        let found: Vec<_> = re.captures_iter(d).collect();
        let [m] = &found[..] else { bail!(LOOKS) };
        let id = a + m.get(2).context("code")?.end();
        let id = id.wrapping_add_signed(i32::from_le_bytes(m[2].try_into()?) as isize);
        if pe.bytes(id, ID.len()) != Some(ID) {
            bail!(LOOKS)
        }
        let at = a + m.get(1).context("code")?.start();
        let to = calls(pe, at, at + 5).first().context(LOOKS)?.1;
        self.calls.push(call(pe, at, to, With::Account, 0)?);
        Ok(())
    }
    /// Next to the name and before the badges on small profiles, which are made in another place than the whole ones.
    pub fn small_profiles(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: small profiles look different";
        self.lines()?;
        let [f] = pe.users_of(b"profile-name-trailing")?[..] else { bail!(LOOKS) };
        let (a, b) = pe.function_range(f)?;
        let d = pe.bytes(a, b - a).context("code")?;
        let one = |re: &str| -> Result<(usize, usize)> {
            let re = Regex::new(re)?;
            let mut m = re.captures_iter(d);
            let (Some(m), None) = (m.next(), m.next()) else { bail!(LOOKS) };
            let at = a + m.get(1).context("code")?.start();
            Ok((at, calls(pe, at, at + 5).first().context(LOOKS)?.1))
        };
        // The name: mov rcx, rsi; mov rdx, r14; call; nop; mov [rbp + ..], rax; movzx eax, byte [rdi + ..]; test al, 1
        let name = one(r"(?s-u)\x48\x89\xf1\x4c\x89\xf2(\xe8)....\x90\x48\x89\x85....\x0f\xb6\x87....\xa8\x01")?;
        // The badges: lea rcx, "profile-badges"; mov edx, 14; call; nop; mov rdx, rax; mov esi, ebx; jmp; xor edx, edx; ..; lea rcx, [list]; call
        let re = Regex::new(r"(?s-u)\x48\x8d\x0d(....)\xba\x0e\x00\x00\x00\xe8....\x90\x48\x89\xc2\x89\xde\xeb.\x31\xd2")?;
        let ids: Vec<usize> = re
            .captures_iter(d)
            .map(|m| {
                let g = m.get(1).unwrap();
                (a + g.end()).wrapping_add_signed(int(g.as_bytes()) as isize)
            })
            .collect();
        if !matches!(ids[..], [id] if pe.bytes(id, 14) == Some(b"profile-badges")) {
            bail!(LOOKS)
        }
        let badges = one(r"(?s-u)\x90\x48\x89\xc2\x89\xde\xeb.\x31\xd2.{40,80}?\x48\x8d\x8d....(\xe8)")?;
        // Whose it is: mov rdi, rdx: what it's made from; ..; lea r14, [rdi + id]; mov rdx, r14; call; ..; mov r8, [r14]; lea rdx, [..]; mov byte [rdx + 16], 24: a text with it
        let whose = Regex::new(r"(?s-u)^.{0,80}\x48\x89\xd7.{0,200}?\x4c\x8d\xb7(....)\x4c\x89\xf2\xe8.{20,120}?\x4d\x8b\x06\x48\x8d\x95....\xc6\x42\x10\x18")?;
        let whose = whose.captures(d).context(LOOKS)?;
        // That's still in rdi between the two: there's no mov rdi, .. or lea rdi, ..
        let between = pe.bytes(badges.0, name.0.checked_sub(badges.0).context(LOOKS)?).context("code")?;
        if Regex::new(r"(?s-u)\x48\x8b[\x38-\x3f\x78-\x7f\xb8-\xbf]|\x48\x89[\xc7\xcf\xd7\xdf\xe7\xef\xf7]|\x48\x8d[\x3d\x7d\xbd]")?.is_match(between) {
            bail!(LOOKS)
        }
        self.calls.extend([call(pe, name.0, name.1, With::SmallName, 0)?, call(pe, badges.0, badges.1, With::SmallBadges, 0)?]);
        self.values.push((0xe88, int(&whose[1]) as u64));
        Ok(())
    }
    /// Next to the name on embeds of profiles.
    pub fn embeds(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: embeds of profiles look different";
        let (gap, shrink) = self.lines()?;
        let push = self.push.as_ref().context(LOOKS)?.0;
        let [f] = pe.users_of(b"profile-embed-display-name-row")?[..] else { bail!(LOOKS) };
        let (a, b) = pe.function_range(f)?;
        let d = pe.bytes(a, b - a).context("code")?;
        let to = |at: usize| calls(pe, a + at, a + at + 5).first().map(|c| c.1);
        // The line: .. gap; nop; ..; mov rcx, rax; call shrink; nop; mov [rbp + line], rax
        let line = Regex::new(r"(?s-u)\x0f\x28\xc8(\xe8)....\x90(?:\x88\x9d....){0,3}\x48\x89\xc1(\xe8)....\x90\x48\x89\x85(....)")?;
        let line: Vec<_> =
            line.captures_iter(d).filter(|m| [(1, gap), (2, shrink)].iter().all(|(i, f)| m.get(*i).and_then(|c| to(c.start())) == Some(*f))).collect();
        let [line] = &line[..] else { bail!(LOOKS) };
        // The name goes in: mov rcx, [rbp + line]; xor edx, edx; mov [rbp + ..], dl ..; mov rdx, rax; call
        let after = line.get(0).context("code")?.end();
        let add = Regex::new(r"(?s-u)\x48\x8b\x8d(....)\x31\xd2(?:\x88\x95....){0,3}\x48\x89\xc2(\xe8)")?;
        let m = add.captures_iter(&d[after..]).find(|m| m[1] == line[3]).context(LOOKS)?;
        let at = after + m.get(2).context("code")?.start();
        let add = to(at).context(LOOKS)?;
        let (x, y) = pe.function_range(add)?;
        if at - after > 0x600 || !calls(pe, x, y).iter().any(|c| c.1 == push) {
            bail!(LOOKS)
        }
        // Who it is: mov [rbp + id], rdx at the start. What the name is drawn from in between has it after the text:
        // mov rcx, [rbp + id]; mov [rbp + from + 10h], rcx; movups [rbp + from], xmm0
        let int = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap());
        let first = Regex::new(r"(?s-u)\x48\x89\x95(....)")?;
        let id = &first.captures(&d[..0x80]).context(LOOKS)?[1];
        let from = Regex::new(r"(?s-u)\x48\x8b\x8d(....)\x48\x89\x8d(....)\x0f\x11\x85(....)")?;
        if !from.captures_iter(&d[after..at]).any(|m| m[1] == *id && int(&m[2]) - int(&m[3]) == 16) {
            bail!(LOOKS)
        }
        self.values.push((0xd40, int(id) as i64 as u64));
        self.calls.push(call(pe, a + at, add, With::Embed, 0)?);
        Ok(())
    }
    /// What makes lines, found with the profiles: the room between things, and that they may shrink.
    fn lines(&self) -> Result<(usize, usize)> {
        let has = |o: usize| self.functions.iter().find(|f| f.0 == o).map(|f| f.1);
        let (Some(gap), Some(shrink), Some(_), Some(_)) = (has(0x980), has(0x978), has(0x918), has(SPACING)) else {
            bail!("{WHAT}: how to make lines not found")
        };
        Ok((gap, shrink))
    }
    /// Texts for icons that are pointed at, and clicks on them.
    pub fn tips(&mut self, pe: &Pe) -> Result<()> {
        let has = |o: usize| self.functions.iter().find(|f| f.0 == o).map(|f| f.1);
        let (Some(new), Some(_)) = (has(0x48), has(0x70)) else { bail!("{WHAT}: how to add icons not found") };
        let near = |f: usize| -> Result<(usize, &[u8], Vec<(usize, usize)>)> {
            let (a, b) = pe.function_range(f)?;
            Ok((a, pe.bytes(a, b - a).context("code")?, calls(pe, a, b)))
        };
        let int = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap()) as isize;
        // Discord's clickable things start as a box with an id, and a hand for the pointer:
        // call style; nop; mov byte [rax + look], 5; lea rcx, [rsi + box]
        let look = only(pe, r"(?s-u)\xc6\x80....\x05\x48\x8d\x8e", "clickable things")?;
        let (_, _, c) = near(pe.function_start(look)?)?;
        let [(_, n), _, (_, id), (at, style), ..] = c[..] else { bail!("{WHAT}: clickable things look different") };
        if n != new || at + 6 != look {
            bail!("{WHAT}: clickable things look different")
        }
        let look = int(pe.bytes(look + 2, 4).context("code")?) as u64;
        // tooltip(result, box, text, distance): mov [..], rcx; .. dword [..], 100h; mov dword [rsp + 20h], 0; movss [..], xmm6; xorps
        let tip = pe.function_start(only(
            pe,
            r"(?s-u)\xc7\x84\x24....\x00\x01\x00\x00\xc7\x44\x24\x20\x00\x00\x00\x00\xf3\x0f\x11\xb4\x24....\x0f\x57\xc0",
            "texts for things pointed at",
        )?)?;
        // Who uses it: lea rcx, [rbp + made]; ..; movaps xmm3, xmm6; call; nop; lea rdx, [rbp + box]; lea rcx, [..]; mov r8d, 88h;
        // call to copy; ..; lea rcx, [rbp + made]; call to drop the rest. Later the box becomes a child.
        let used = Regex::new(
            r"(?s-u)\x48\x8d\x8d(....).{7,20}?\x0f\x28\xde\xe8....\x90\x48\x8d\x95(....)\x48\x8d\x8d....\x41\xb8\x88\x00\x00\x00\xe8.{4,24}?\x48\x8d\x8d(....)(\xe8)....\x90",
        )?;
        let at = *pe.callers(tip)?.first().context("icons next to names: texts for things pointed at not found")?;
        let (a, d, c) = near(at)?;
        let m = used.captures(&d[at - a - 40..]).context("icons next to names: texts for things pointed at look different")?;
        let inside = int(&m[2]) - int(&m[1]);
        let drop = at - 40 + m.get(4).context("code")?.start();
        let after = &c[c.iter().position(|c| c.0 == drop).context("icons next to names: texts for things pointed at look different")?..];
        let drop = after[0].1;
        if m[1] != m[3] || inside != 0x48 || !c.iter().any(|c| c.1 == id) {
            bail!("{WHAT}: texts for things pointed at look different")
        }
        // child(result, box, box with an id): makes a child of it, and puts it into the box's list (add rcx, list; jmp).
        let child = after
            .iter()
            .find_map(|c| match near(c.1).ok()?.2[..] {
                [(_, child), (_, push), _] if matches!(pe.bytes(push, 5), Some([0x48, 0x83, 0xc1, _, 0xe9])) => Some(child),
                _ => None,
            })
            .context("icons next to names: boxes look different")?;
        // What a click on a clickable thing does: mov byte [r9 + goes on], 0; mov rsi, [rcx]; cmp byte [rsi + 20h], 1; ..
        let does = pe.function_start(only(pe, r"(?s-u)\x41\xc6\x81....\x00\x48\x8b\x31\x80\x7e\x20\x01\x75.\x80\x7a.\x02\x74", "clicks")?)?;
        let tables: Vec<usize> = pe
            .find_rdata(&(pe.base + does).to_le_bytes())?
            .into_iter()
            .filter(|t| pe.u64_at(t + 8) == Some(pe.base + does) && pe.u64_at(t - 24) == Some(8))
            .map(|t| t - 32)
            .collect();
        let mut clicks: Vec<usize> = pe.lea_refs_any(tables)?.into_iter().filter_map(|r| pe.function_start(r.0).ok()).collect();
        clicks.dedup();
        let [click] = clicks[..] else { bail!("{WHAT}: found {} ways to click", clicks.len()) };
        // It takes the handler, and 8 bytes more, from r8 into 28h bytes of new memory.
        let takes = Regex::new(r"(?s-u)\x41\x0f\x10\x00.{4,7}\x49\x8b\x40\x10.{4,7}\xe8....\xb9\x28\x00\x00\x00\xba\x08\x00\x00\x00\xe8")?;
        let (_, d, c) = near(click)?;
        if !takes.is_match(d) {
            bail!("{WHAT}: clicks look different")
        }
        let [(_, ready), (_, memory), ..] = c[..] else { bail!("{WHAT}: clicks look different") };
        let text = only(
            pe,
            r"(?s-u)\x41\x57\x41\x56\x56\x57\x53\x48\x83\xec\x40\x4c\x89\xc7\x48\x89\xd3\x48\x89\xce\x4c\x8d\x74\x24\x28\x4c\x89\xf1\xe8....\x41\x80\x3e\xff\x74",
            "ways to make a text",
        )?;
        // Children that draw themselves: 168h bytes, with what Discord fills in for its own.
        let node = pe.function_start(only(pe, r"(?s-u)\x41\xb8\x68\x01\x00\x00\x48\x8b\x8d....\x48\x8b\x95....\xeb", "ways to draw")?)?;
        let own = Regex::new(
            r"(?s-u)\x48\xc7\x06\x02\x00\x00\x00\x48\xc7\x46\x28\x11\x00\x00\x00\x48\x89\x46\x30\x48\x8d\x05(....)\x48\x89\x46\x38\xc6\x86\x40\x01\x00\x00\xff\x48\xc7\x86\x58\x01\x00\x00\x08\x00\x00\x00\x48\xc7\x86\x60\x01\x00\x00\x00\x00\x00\x00",
        )?;
        if pe.code_matches(&own)?.len() < 3 {
            bail!("{WHAT}: ways to draw look different")
        }
        // Who asks them: the fourth or fifth thing they can do, with the window and the app. 2 after the result means there is none.
        only(
            pe,
            r"(?s-u)\x48\x8b\x40\x20\x48\xff\xca\x48\x83\xe2\xf0\x48\x01\xca\x48\x83\xc2\x10.{14}\x48\x89\x7c\x24\x20\x48\x8d\x8d....\x4c\x8d\x85....\x4d\x89\xe1\xff\x15....\x90\x0f\xb6\x9d....\x80\xfb\x02",
            "ways to have something drawn",
        )?;
        let push = self.push.as_ref().context("icons next to names: adding a child not found")?.0;
        let boxes: Vec<usize> =
            lines(pe)?.into_iter().filter(|l| pe.function_range(l.1).is_ok_and(|(x, y)| calls(pe, x, y).iter().any(|c| c.1 == push))).map(|l| l.2[0]).collect();
        let Some(other) = boxes.first().filter(|b| boxes.iter().all(|x| x == *b)) else { bail!("{WHAT}: boxes not found") };
        let post = pe.import("PostThreadMessageW").context("icons next to names: no way to tell")?;
        self.functions.extend([
            (0x990, id),
            (0x998, tip),
            (0x9a0, click),
            (0x9a8, text),
            (0x9b0, child),
            (0x9b8, style),
            (0x9d0, node),
            (0x9d8, ready),
            (0x9e0, memory),
            (0x9e8, post),
            (0xa68, *other),
            (0xa70, drop),
        ]);
        self.values.extend([(0x9c0, look), (0x9c8, inside as u64)]);
        Ok(())
    }
    /// UserVoiceShow: icons that can be clicked have the colours of Discord's own.
    pub fn colours(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: colours of icons look different";
        if !self.functions.iter().any(|f| f.0 == 0x9b8) {
            bail!("{WHAT}: how to add things to click not found")
        }
        let (a, d) = friend(pe)?;
        let to = |at: usize| calls(pe, at, at + 5).first().map(|c| c.1);
        // Buttons for friends: mov rcx, [rbp + app]; call theme; nop; mov rcx, [rax + 10h]; mov rdx, [rax + 18h]; test rcx, rcx; then
        // cmp ecx, 2; jne; add rax, 10h; jmp; add rax, 70h
        let theme = Regex::new(r"(?s-u)\x48\x8b\x8d(....)(\xe8)....\x90\x48\x8b\x48\x10\x48\x8b\x50\x18\x48\x85\xc9")?;
        let mut themes: Vec<_> = theme.captures_iter(d).filter_map(|m| Some((int(&m[1]), to(a + m.get(2)?.start())?))).collect();
        themes.dedup();
        let [(_, theme)] = themes[..] else { bail!("{LOOKS}: {} themes", themes.len()) };
        if !Regex::new(r"(?s-u)\x83\xf9\x02\x75.\x48\x83\xc0\x10\xeb.\x48\x83\xc0\x70")?.is_match(d) {
            bail!("{LOOKS}: kinds of themes")
        }
        // The icon's: mov r8d, [rax + colour]; ..; call, which sets it in the style of its box: mov dword [rax + text], 1; movups xmm0, ..; movups [rax + text + 4], xmm0
        let (loads, sets) = (Regex::new(r"(?s-u)\x44\x8b\x80(....)")?, Regex::new(r"(?s-u)\xc7\x80(....)\x01\x00\x00\x00\x0f\x10\x85....\x0f\x11\x80(....)")?);
        let mut icons = vec![];
        for m in loads.captures_iter(d) {
            let at = a + m.get(0).context("code")?.end();
            let Some((_, f)) = calls(pe, at, at + 70).first().copied() else { continue };
            let Some((b, e)) = pe.function_range(f).ok().filter(|r| r.1 - r.0 < 0x100) else { continue };
            if let Some(s) = sets.captures(pe.bytes(b, e - b).context("code")?) {
                if int(&s[2]) == int(&s[1]) + 4 {
                    icons.push((int(&m[1]), int(&s[1])))
                }
            }
        }
        icons.sort();
        icons.dedup();
        let [(usual, text)] = icons[..] else { bail!("{LOOKS}: {icons:x?}") };
        // text colour(result, style, rgba): .. mov r8d, 280h; call to copy; nop; lea rcx, ..; mov edx, edi; call; nop; mov dword [rbp + text], 1; movups; movups
        let coloured = only(
            pe,
            r"(?s-u)\x44\x89\xc7\x48\x89\xce\x48\x8d\x4d.\x41\xb8\x80\x02\x00\x00\xe8....\x90\x48\x8d\x8d....\x89\xfa\xe8....\x90\xc7\x45.\x01\x00\x00\x00\x0f\x10\x85....\x0f\x11\x45.",
            "ways to colour text",
        )?;
        let b = pe.bytes(coloured, 72).context("code")?;
        if (b[39] as i8 as i32 - b[9] as i8 as i32) != text || b[54] != b[39] + 4 {
            bail!("{LOOKS}: styles")
        }
        let colour = to(coloured + 30 + 1).context(LOOKS)?;
        // Discord does that for what's pointed at, mostly with the colour after the usual one.
        let set = pe.function_start(coloured)?;
        let next = pe
            .callers(set)?
            .into_iter()
            .filter(|c| pe.bytes(c - 60, 60).and_then(|b| loads.captures_iter(b).last().map(|m| int(&m[1]))) == Some(usual + 4))
            .count();
        if next < 10 {
            bail!("{LOOKS}: {next}")
        }
        // Such a style gets memory of its own, and then a place: call what a box has; nop; mov rcx, rax; add rax, place; mov [rbp + ..], rax; cmp qword [rcx + place], 0; je
        // or, for groups: call; nop; add rax, place; mov [rbp + ..], rax; mov rcx, rax; call to drop; nop; movaps xmm0, ..
        let most = |re: &str| -> Result<(usize, u32)> {
            let re = Regex::new(re)?;
            let mut n: HashMap<(usize, u32), usize> = HashMap::new();
            for at in pe.code_matches(&re)? {
                let m = re.captures(pe.bytes(at, 40).context("code")?).context("code")?;
                if let Some(f) = to(at) {
                    *n.entry((f, int(&m[1]) as u32)).or_default() += 1
                }
            }
            let mut n: Vec<_> = n.into_iter().map(|n| (n.1, n.0)).collect();
            n.sort();
            n.reverse();
            match n[..] {
                [(x, f), (y, _), ..] if x > 20 && x * 2 > y * 3 => Ok(f),
                _ => bail!("{LOOKS}: {n:x?}"),
            }
        };
        let (has, place) = most(r"(?s-u)\xe8....\x90\x48\x89\xc1\x48\x05(....)\x48\x89\x85....\x48\x83\xb9....\x00\x74")?;
        let (same, group) = most(r"(?s-u)\xe8....\x90\x48\x05(....)\x48\x89\x85....\x48\x89\xc1\xe8....\x90\x0f\x28\x85")?;
        // What makes a style is what comes first in those that colour text: lea rcx, ..; call; and then text colour, ready, memory.
        let (ready, memory) = (self.functions.iter().find(|f| f.0 == 0x9d8).context(LOOKS)?.1, self.functions.iter().find(|f| f.0 == 0x9e0).context(LOOKS)?.1);
        let mut new: Vec<usize> = pe
            .callers(set)?
            .into_iter()
            .filter_map(|c| {
                let (x, y) = pe.function_range(c).ok().filter(|r| r.1 - r.0 < 0x200)?;
                match calls(pe, x, y).iter().map(|c| c.1).collect::<Vec<_>>()[..] {
                    [new, s, r, m, _, h, ..] if s == set && r == ready && m == memory && h == has => Some(new),
                    _ => None,
                }
            })
            .collect();
        new.sort();
        new.dedup();
        let ([new], true) = (&new[..], same == has) else { bail!("{LOOKS}: {} styles", new.len()) };
        self.functions.extend([(0xde0, theme), (0xe00, colour), (0xe08, *new), (0xe20, has)]);
        // What puts icons next to names in messages and direct messages has no app, but the functions around that do.
        for (with, o) in [(false, 0xfd0), (true, 0xfd8)] {
            let Some(c) = self.calls.iter().find(|c| if with { matches!(c.with, With::Reason) } else { matches!(c.with, With::Dm) }) else { continue };
            if let Some(app) = app(pe, c.at, theme)? {
                self.values.push((o, app as u64))
            }
        }
        self.values.extend([(0xde8, usual as u64), (0xdf0, usual as u64 + 4), (0xdf8, text as u64), (0xe10, place as u64), (0xe18, group as u64)]);
        Ok(())
    }
    /// UserVoiceShow: before the buttons in the list of friends.
    pub fn friends(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: the list of friends looks different";
        let look = self.values.iter().find(|v| v.0 == 0x9c0).context(LOOKS)?.1 as i32;
        if !self.functions.iter().any(|f| f.0 == 0xde0) {
            bail!("{WHAT}: colours of icons not found")
        }
        let (a, d) = friend(pe)?;
        let to = |at: usize| calls(pe, at, at + 5).first().map(|c| c.1);
        // Each button goes into a list: mov rsi, [rbp + length]; cmp rsi, [rbp + room]; jne; lea rcx, [rbp + room]; call grow; nop; mov rax, [rbp + start]; mov rcx, rsi; shl rcx, 5
        let grows =
            Regex::new(r"(?s-u)\x48\x8b\xb5(....)\x48\x3b\xb5(....)\x75.\x48\x8d\x8d(....)(\xe8)....\x90\x48\x8b\x85(....)\x48\x89\xf1\x48\xc1\xe1\x05")?;
        let mut lists: Vec<_> = grows
            .captures_iter(d)
            .filter(|m| m[2] == m[3] && int(&m[1]) == int(&m[2]) + 16 && int(&m[5]) == int(&m[2]) + 8)
            .filter_map(|m| Some((int(&m[2]), to(a + m.get(4)?.start())?)))
            .collect();
        lists.dedup();
        let [(list, grow)] = lists[..] else { bail!("{LOOKS}: {} lists", lists.len()) };
        // The list goes into a box: mov rax, [rbp + length]; lea r8, ..; mov [r8 + 10h], rax; movups xmm0, [rbp + room]; movaps [r8], xmm0; ..; lea rcx, ..; lea rdx, ..; call
        let used = Regex::new(
            r"(?s-u)\x48\x8b\x85(....)\x4c\x8d\x85....\x49\x89\x40\x10\x0f\x10\x85(....)\x41\x0f\x29\x00(?:\xc6\x85.....){0,4}\x48\x8d\x8d....\x48\x8d\x95....(\xe8)",
        )?;
        let used: Vec<_> = used.captures_iter(d).filter(|m| int(&m[2]) == list && int(&m[1]) == list + 16).collect();
        let [m] = &used[..] else { bail!("{LOOKS}: {} uses", used.len()) };
        let at = a + m.get(3).context("code")?.start();
        let all = to(at).context(LOOKS)?;
        // That takes the three parts of the list, 32 bytes for each thing in it, and copies the box.
        let (x, y) = pe.function_range(all)?;
        let takes = Regex::new(r"(?s-u)\x49\x8b\x00\x49\x8b\x48\x08\x4d\x8b\x40\x10\x49\xc1\xe0\x05\x49\x01\xc8.*\x41\xb8\x88\x00\x00\x00")?;
        if !takes.is_match(pe.bytes(x, y - x).context("code")?) {
            bail!("{LOOKS}: how it's filled")
        }
        // The row's id: lea r15, [rbp + user], later mov [r8], r15; lea rax, how it's written; ..; lea rdx, "friend-row:{}"
        let ids = Regex::new(r"(?s-u)\x4c\x8d\xbd(....)")?;
        let id = int(&ids.captures_iter(&d[..at - a]).last().context(LOOKS)?[1]);
        let named = Regex::new(r"(?s-u)^.{0,400}?\x4c\x8d\x85....\x4d\x89\x38\x48\x8d\x05....\x49\x89\x40\x08(?:\xc6\x85.....){0,3}\x48\x8d\x15(....)")?;
        let m = named.captures(&d[at - a..]).context("icons next to names: the list of friends looks different: ids")?;
        let g = m.get(1).context("code")?;
        if pe.bytes((at + g.end()).wrapping_add(int(&m[1]) as isize as usize), 14) != Some(b"\x0bfriend-row:\xc0\x00") {
            bail!("{LOOKS}: ids")
        }
        // .. which is in what the row is made from: mov rax, [r14 + user]; ..; mov [rbp + user], rax
        let theme = Regex::new(r"(?s-u)\x48\x8b\x8d(....)\xe8....\x90\x48\x8b\x48\x10\x48\x8b\x50\x18\x48\x85\xc9")?;
        let app = int(&theme.captures(d).context(LOOKS)?[1]);
        // The buttons: what sets which part of their style, always the same for each of them.
        let (mut width, mut round, mut fixed, mut back, mut bytes) = (vec![], vec![], vec![], vec![], vec![]);
        let size = Regex::new(r"(?s-u)\x66\x0f\x7e\xd0\x48\xc1\xe0\x20\x48\x89\x82(....)\x48\x89\x82(....)")?;
        let corners = Regex::new(r"(?s-u)\x0f\x28\x05....\x0f\x11\x82(....)\x0f\x11\x82(....)")?;
        let none = Regex::new(r"(?s-u)\x0f\x28\x05....\x0f\x11\x82(....)\xb8\xff\xff\xff\xff\x48\x89\x82(....)")?;
        let byte = Regex::new(r"(?s-u)\xc6\x82(....)(.)\x41\xb8")?;
        let fill = Regex::new(
            r"(?s-u)\x48\x8d\x4d(.)\x41\xb8....\xe8....\x90\x48\x8d\x8d....\x89\xfa\xe8....\x90\x48\xc7\x85(....)\x00\x00\x00\x00\x0f\x10\x85....\x0f\x11\x85",
        )?;
        let mut seen: Vec<usize> = calls(pe, a, a + d.len()).into_iter().map(|c| c.1).collect();
        seen.sort();
        seen.dedup();
        for f in seen {
            let Some((x, y)) = pe.function_range(f).ok().filter(|r| r.0 == f && r.1 - r.0 < 0x100) else { continue };
            let b = pe.bytes(x, y - x).context("code")?;
            if let Some(m) = size.captures(b) {
                if int(&m[2]) == int(&m[1]) + 8 {
                    width.push(int(&m[1]))
                }
            }
            if let Some(m) = corners.captures(b) {
                if int(&m[2]) == int(&m[1]) + 16 {
                    round.push(int(&m[1]))
                }
            }
            if let Some(m) = none.captures(b) {
                fixed.push((int(&m[1]), int(&m[2])))
            }
            if let Some(m) = byte.captures(b) {
                bytes.push((int(&m[1]), m[2][0]))
            }
            if let Some(m) = fill.captures(b) {
                back.push((f, int(&m[2]) - m[1][0] as i8 as i32))
            }
        }
        let ([width], [round], [(grow_, basis)], [(fill, back)]) = (&width[..], &round[..], &fixed[..], &back[..]) else {
            bail!("{LOOKS}: {width:x?} {round:x?} {fixed:x?} {back:x?}")
        };
        if [(look - 6, 1), (look - 4, 4), (look - 1, 4)].iter().any(|b| !bytes.contains(b)) {
            bail!("{LOOKS}: {bytes:x?}")
        }
        // Two backgrounds: mov r8d, [rax + colour]; ..; call fill. The second is for a row that's pointed at.
        let loads = Regex::new(r"(?s-u)\x44\x8b\x40(.)")?;
        let mut colours: Vec<u8> = loads
            .captures_iter(d)
            .filter(|m| {
                let at = a + m.get(0).unwrap().end();
                calls(pe, at, at + 70).first().is_some_and(|c| c.1 == *fill)
            })
            .map(|m| m[1][0])
            .collect();
        let first = colours.first().copied();
        colours.sort();
        colours.dedup();
        let [usual, pointed] = colours[..] else { bail!("{LOOKS}: {colours:x?}") };
        if first != Some(usual) || pointed != usual + 4 || !pe.users_of(b"friend-row")?.contains(&a) {
            bail!("{LOOKS}: {colours:x?}")
        }
        self.functions.push((0xe68, grow));
        self.values.extend([
            (0xe28, *grow_ as u64),
            (0xe30, *basis as u64),
            (0xe38, *round as u64),
            (0xe40, *back as u64),
            (0xe48, usual as u64),
            (0xe50, pointed as u64),
            (0xe58, id as i64 as u64),
            (0xe60, app as i64 as u64),
            (0xe70, *width as u64),
        ]);
        self.calls.push(call(pe, at, all, With::Friend, 0)?);
        Ok(())
    }
    /// SortFriendRequests: a date before the buttons in the list of friends, in the font of code, with the colour of text there that's less important.
    pub fn dates(&mut self, pe: &Pe) -> Result<()> {
        let has = |o: usize| self.functions.iter().find(|f| f.0 == o).map(|f| f.1).or(self.values.iter().find(|v| v.0 == o).map(|v| v.1 as usize));
        let (Some(colour), true) = (has(0xab8), [0x58, 0x78, 0x998, 0x9b0, 0x9b8, 0xaa0, 0xde0, 0xe28, 0xe68, 0x1008].iter().all(|o| has(*o).is_some())) else {
            bail!("{WHAT}: the list of friends, texts or tooltips not found")
        };
        let (a, d) = friend(pe)?;
        // The name's, and after it that of what's below: mov r8d, [rax + colour]; ..; call
        let loads = Regex::new(r"(?s-u)\x44\x8b\x80(....)")?;
        let texts: Vec<i32> = loads
            .captures_iter(d)
            .filter(|m| {
                let at = a + m.get(0).unwrap().end();
                calls(pe, at, at + 70).first().is_some_and(|c| c.1 == colour)
            })
            .map(|m| int(&m[1]))
            .collect();
        let [name, muted] = texts[..] else { bail!("{WHAT}: the list of friends looks different: texts {texts:x?}") };
        // Colours are in the order of their names: "text-muted", and a few later "text-strong".
        if !(4..0x80).contains(&(name - muted)) {
            bail!("{WHAT}: the list of friends looks different: texts {texts:x?}")
        }
        self.values.push((0x1000, muted as u64));
        Ok(())
    }
    /// CallTimer: how long you've been in a call, below the channel's name in the voice panel.
    pub fn panel(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: voice panel looks different";
        if !self.functions.iter().any(|f| f.0 == 0xae8) {
            bail!("{WHAT}: how to show times not found")
        }
        // The scope's window, and the rest of what it's found with: mov ebp, [rcx + id]; mov r15d, [rcx + id + 4]; movups xmm0, ..; movups xmm1, ..
        let scope = pe.function_start(only(
            pe,
            r"(?s-u)\x8b\xa9....\x44\x8b\xb9....\x0f\x10\x81....\x0f\x10\x89....\x48\x8d\x4c\x24.\x0f\x11\x49\x18\x0f\x11\x41\x08\x89\x29\x44\x89\x79\x04\xe8",
            "scopes",
        )?)?;
        // Those who show such times take a copy of it: 38h bytes, with something shared at +8, +20h and +28h.
        // mov r9, [rax + 20h]; lock inc [r9]; jle; mov r10, [rax + 30h]; mov r11, [rax + 10h]; mov .., [rax + 18h]; mov rax, [rax + 28h]; lock inc [rax]
        let copy = Regex::new(r"(?s-u)\x4c\x8b\x48\x20\xf0\x49\xff\x01\x0f\x8e....\x4c\x8b\x50\x30\x4c\x8b\x58\x10.\x8b.\x18\x48\x8b\x40\x28\xf0\x48\xff\x00")?;
        let tick = self.functions.iter().find(|f| f.0 == 0xae8).context(LOOKS)?.1;
        let mut copies = 0;
        for c in pe.callers(tick)? {
            let (a, b) = pe.function_range(c)?;
            copies += (calls(pe, a, b).iter().any(|c| c.1 == scope) && copy.is_match(pe.bytes(a, b - a).context("code")?)) as usize;
        }
        if copies < 2 {
            bail!("{LOOKS}: {copies}")
        }
        // Who asks children that draw themselves gives them the window, and then the app; the scope takes them in the same order.
        // That text has the line that says "Voice Connected" and then the channel's name: child(child(text, one), the other)
        let push = self.push.as_ref().context(LOOKS)?.0;
        let lines = pe.users_of(b"rtc-channel-line")?;
        let id = pe.lea_refs_any(pe.find_rdata(b"rtc-label-wrapper")?)?;
        let [(at, f)] = id.iter().filter_map(|r| Some((r.0, pe.function_start(r.0).ok()?))).filter(|r| lines.contains(&r.1)).collect::<Vec<_>>()[..] else {
            bail!("{LOOKS}")
        };
        let end = pe.function_range(f)?.1.min(at + 0x130);
        let c = calls(pe, at, end);
        let Some(n) = c.windows(3).position(|w| w[0].1 == w[1].1 && w[1].1 == w[2].1) else { bail!("{LOOKS}") };
        let ((one, add), two) = (c[n], c[n + 1].0);
        let (x, y) = pe.function_range(add)?;
        // mov rcx, rax; mov rdx, r14; call; ..; mov rdx, [rbp + name]; ..; mov rcx, rax; call
        let both = Regex::new(r"(?s-u)^\x48\x89\xc1\x4c\x89\xf2\xe8....\x90\x48\x8b\x55..{0,24}\x48\x89\xc1$")?;
        if !calls(pe, x, y).iter().any(|c| c.1 == push) || !both.is_match(pe.bytes(one - 6, two + 6 - one).context("code")?) {
            bail!("{LOOKS}")
        }
        self.functions.push((0xdd0, scope));
        self.calls.push(call(pe, two, add, With::Panel, 0)?);
        Ok(())
    }
    /// ShowHiddenChannels: where Discord looks up what kind of channel is to be opened, to join a voice channel instead, or show its call.
    pub fn openings(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "opening channels looks different";
        // call; nop; ..; test rax, rax; je; movzx .., word [rax + kind]; ..
        let find = |re: &str| -> Result<Vec<(usize, usize, usize, usize)>> {
            let re = Regex::new(re)?;
            pe.code_matches(&re)?
                .into_iter()
                .map(|at| {
                    let b = pe.bytes(at, 80).context("code")?;
                    let kind = int(&re.captures(b).context("code")?[1]) as usize;
                    Ok((at, (at + 5).wrapping_add_signed(int(&b[1..5]) as isize), kind, pe.function_start(at)?))
                })
                .collect()
        };
        // Whether a click joins it: none (-2) unless it's for voice (2) or a stage (13).
        let join = find(r"(?s-u)\xe8....\x90?\x48\x89.\x66.\xfe\xff\x48\x85\xc0\x74.\x0f\xb7.(..\x00\x00)\x83\xf8\x02\x74.\x83\xf8\x0d\x75")?;
        let [join] = join[..] else { bail!("{WHAT}: {LOOKS} (joining: {})", join.len()) };
        // Showing the chat, unless it's a forum or alike (14 to 16).
        let chat = find(
            r"(?s-u)\xe8....\x90?\x48\x85\xc0\x74.\x44\x0f\xb7.(..\x00\x00)\xeb.\x66\x41.\xfe\xff\x48\x8d\x4d.\xe8....\x90?\x41\x0f\xbf.\x83\xc0\xf2\x66\x83\xf8\x03",
        )?;
        let [chat] = chat[..] else { bail!("{WHAT}: {LOOKS} (chat: {})", chat.len()) };
        let within = |f: usize, to: usize| -> Result<bool> {
            let (a, b) = pe.function_range(f)?;
            Ok(calls(pe, a, b).iter().any(|c| c.1 == to))
        };
        // Showing the call of the first two, or else the chat.
        let call_view = find(r"(?s-u)\xe8....\x90?\x48\x85\xc0\x74.\x44\x0f\xb7.(..\x00\x00)\x48\x8d\x4d.\xe8....\x90?\x41\x83.\x02\x74.\x41\x83.\x0d\x75")?;
        let mut view = vec![];
        for x in call_view {
            if within(x.3, chat.3)? {
                view.push(x)
            }
        }
        // What opening one starts with, which also needs its server: mov .., [rax]; mov .., [rax + 8]
        let mut first = vec![];
        for x in find(r"(?s-u)\xe8....\x90?\x48\x85\xc0\x74.\x44\x0f\xb7.(..\x00\x00)[\x48-\x4f]\x8b.[\x48-\x4f]\x8b.\x08\xeb.\x66\x41.\xfe\xff")? {
            for c in pe.callers(x.3)? {
                if within(c, join.3)? {
                    first.push(x);
                    break;
                }
            }
        }
        let ([view], [first]) = (&view[..], &first[..]) else { bail!("{WHAT}: {LOOKS} (views: {}, first: {})", view.len(), first.len()) };
        let all = [join, chat, *view, *first];
        if all.iter().any(|x| (x.1, x.2) != (join.1, join.2)) || join.2 > 0x140 {
            bail!("{WHAT}: {LOOKS}")
        }
        self.values.push((0xe78, join.2 as u64));
        // Given a voice channel, this one joins it.
        self.functions.push((0xfe8, view.3));
        for x in all {
            self.calls.push(call(pe, x.0, x.1, With::Kind, 0)?)
        }
        Ok(())
    }
    /// UserVoiceShow: joining a voice channel, which is what a click on it in the list does, when a link to it is opened.
    pub fn joining(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "going to channels looks different";
        if !self.functions.iter().any(|f| f.0 == 0xfe8) {
            bail!("{WHAT}: how to join channels not found")
        }
        // One of those that go somewhere: mov r12, [rdx]; mov rbx, [rdx + 0x28]; ..; cmp r12d, 8: what it is, and the channel
        let place = Regex::new(r"(?s-u)\x4c\x8b\x22\x48\x8b\x5a\x28.{0,80}?\x41\x83\xfc\x08\x75")?;
        // mov rcx, rsi; mov rdx, rbx; xor r8d, r8d; xor r9d, r9d; call
        let [at] = pe.code_matches(&place)?[..] else { bail!("{WHAT}: {LOOKS}") };
        let (a, b) = pe.function_range(at)?;
        let d = pe.bytes(a, b - a).context("code")?;
        let go = Regex::new(r"(?s-u)\x48\x89\xf1\x48\x89\xda\x45\x31\xc0\x45\x31\xc9(\xe8....)")?;
        let [ref m] = go.captures_iter(d).collect::<Vec<_>>()[..] else { bail!("{WHAT}: {LOOKS}") };
        let at = a + m.get(1).unwrap().start();
        let [(_, go)] = calls(pe, at, at + 5)[..] else { bail!("{WHAT}: {LOOKS}") };
        // Its sixth argument is the context: mov [rsp + 0x28], r13
        if !d.windows(5).any(|w| w == [0x4c, 0x89, 0x6c, 0x24, 0x28]) {
            bail!("{WHAT}: {LOOKS}")
        }
        for at in pe.callers(go)? {
            self.calls.push(call(pe, at, go, With::Go, 0)?)
        }
        Ok(())
    }
    /// The same for a call in a direct message: what a click on "Join Call" above the messages does. That only joins; starting one is
    /// something else, which asks Discord's server about it first.
    pub fn joining_calls(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "joining calls looks different";
        if !self.calls.iter().any(|c| matches!(c.with, With::Go)) {
            bail!("{WHAT}: how to open links not found")
        }
        // Takes (what happened, channel, window, context): mov rcx, r8; mov rsi, rdx; mov rdi, [r9]; mov rdx, rdi; call for the window's account; cmp dword [rax], 1; ..;
        // mov dword [r9], 0 (no window to ask in); mov [rsp + 20h], rdi; mov rcx, rsi; xor edx, edx (no video); call
        let p = r"(?s-u)\x4c\x89\xc1\x48\x89\xd6\x49\x8b\x39\x48\x89\xfa\xe8....\x90?\x83\x38\x01.{60,140}?\x41\xc7\x01\x00\x00\x00\x00\x48\x89\x7c\x24\x20\x48\x89\xf1\x31\xd2(\xe8....)";
        let at = only(pe, p, "ways to join calls")?;
        let m = Regex::new(p)?.captures(pe.bytes(at, 256).context("code")?).context(LOOKS)?.get(1).context("code")?.start();
        let (join, click) = (calls(pe, at + m, at + m + 5).first().context(LOOKS)?.1, pe.function_start(at)?);
        // Which ends in what's called that.
        let (a, b) = pe.function_range(join)?;
        let named = pe.users_of(b"join call")?;
        if at - click > 0x30 || !calls(pe, a, b).iter().any(|c| named.contains(&c.1)) {
            bail!("{WHAT}: {LOOKS}")
        }
        self.functions.push((8, click));
        Ok(())
    }
    /// Opening somebody's profile when a link to a channel is opened.
    pub fn profile_links(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "how to open profiles looks different";
        if !self.calls.iter().any(|c| matches!(c.with, With::Go)) {
            bail!("{WHAT}: how to open links not found")
        }
        // Takes (workspace, user, a server or none, window, context), and makes from it what the page is about, with the user at 0x80:
        // mov rbx, rdx; mov rdi, rcx; mov rsi, [rsp + window]; mov r14, [rsp + context]; mov rdx, r8; mov r8, r9; mov r9, r14; call the server;
        // lea r8, [rsp + ..]; mov [r8 + 0x80], rbx; mov byte [r8 + ..], 0; mov [r8], rax; mov [r8 + 8], rdx; mov dword [r8 + tab], 0; xor eax, eax
        let re = Regex::new(
            r"(?s-u)\x48\x89\xd3\x48\x89\xcf\x48\x8b\xb4\x24(....)\x4c\x8b\xb4\x24(....)\x4c\x89\xc2\x4d\x89\xc8\x4d\x89\xf1(\xe8....)\x4c\x8d\x44\x24.\x49\x89\x98\x80\x00\x00\x00\x41\xc6\x80....\x00\x49\x89\x00\x49\x89\x50\x08\x41\xc7\x80....\x00\x00\x00\x00\x31\xc0",
        )?;
        let own = pe.users_of_file("nav\\profile_modal.rs")?;
        let mut found = vec![];
        for at in pe.code_matches(&re)? {
            let (a, b) = pe.function_range(at)?;
            let m = re.captures(pe.bytes(at, b - at).context("code")?).context("code")?;
            let c = calls(pe, a, b);
            // What it calls first and last but one is from the same file, and the two it takes from the stack are next to each other.
            if int(&m[2]) - int(&m[1]) != 8 || c.len() != 3 || !c[..2].iter().all(|c| own.contains(&c.1)) {
                bail!("{WHAT}: {LOOKS}")
            }
            // The same for a click on something and for other things.
            found.push((pe.callers(a)?.len(), a));
        }
        let Some(&(_, open)) = found.iter().max() else { bail!("{WHAT}: {LOOKS}") };
        self.functions.push((0x908, open));
        Ok(())
    }
    /// The same for the small one next to something.
    pub fn profile_popouts(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "how to open small profiles looks different";
        if !self.functions.iter().any(|f| f.0 == 0x908) {
            bail!("{WHAT}: how to open profiles not found")
        }
        // Takes (workspace, user, a server or none, a channel or none, what it's next to or none, x, y, window, context). sub rsp, frame; mov r14, r9; mov r12, r8;
        // mov rsi, rdx; mov rdi, rcx; mov r15, [rsp + context]; mov r8, [rsp + window]; mov r13, [rsp + next to]; mov rax, [rsp + channel]; mov rbx, [rsp + is there one];
        // cmp dword [r13], 1; jne; add r13, 4; lea rcx, [zoom]; call; mulss xmm0, [8.]; lea rbp, [rsp + ..]; mov rcx, rbp; mov rdx, r13; mov r8b, 3 (to the right); movaps xmm3, xmm0; call
        let re = Regex::new(
            r"(?s-u)\x48\x81\xec(....)\x4d\x89\xce\x4d\x89\xc4\x48\x89\xd6\x48\x89\xcf\x4c\x8b\xbc\x24(....)\x4c\x8b\x84\x24(....)\x4c\x8b\xac\x24(....)\x48\x8b\x84\x24(....)\x48\x8b\x9c\x24(....)\x41\x83\x7d\x00\x01\x0f\x85....\x49\x83\xc5\x04\x48\x8d\x0d....\xe8....\xf3\x0f\x59\x05....\x48\x8d\x6c\x24.\x48\x89\xe9\x4c\x89\xea\x41\xb0\x03\x0f\x28\xd8\xe8",
        )?;
        let [at] = pe.code_matches(&re)?[..] else { bail!("{WHAT}: {LOOKS}") };
        let open = pe.function_start(at)?;
        let m = re.captures(pe.bytes(at, 200).context("code")?).context("code")?;
        // Eight registers are kept first (12 bytes), then there's the frame: that says which arguments those are.
        let args = int(&m[1]) + 0x40;
        if at - open != 12
            || (2..7).any(|i| int(&m[i]) - args != [0x58, 0x50, 0x38, 0x30, 0x28][i - 2])
            || !pe.users_of_file("nav\\profile_popout.rs")?.contains(&open)
        {
            bail!("{WHAT}: {LOOKS}")
        }
        self.functions.push((0x880, open));
        Ok(())
    }
    /// Opening the messages with somebody when a link to a channel is opened: what "Message" in Discord's menu for people does. Discord goes to the
    /// conversation, and makes it first if there's none.
    pub fn conversations(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "how to open conversations looks different";
        const OF: &str = "discord_desktop_workspace::nav::nav_core::<impl discord_desktop_workspace::workspace::Workspace>::";
        if !self.calls.iter().any(|c| matches!(c.with, With::Go)) {
            bail!("{WHAT}: how to open links not found")
        }
        // Takes (workspace, user, context), and makes a list of one from the user. mov rsi, r8; mov rbx, rdx; mov rdi, rcx; memory(8, 8); mov [rax], rbx; mov ecx, 1;
        // lea rdx, [the list]; mov [rdx], rcx; mov [rdx + 8], rax; mov [rdx + 10h], rcx; lea r8, [no channel]; mov qword [r8], 0; mov rcx, rdi; mov r9, rsi; call
        let re = r"(?s-u)\x56\x57\x53\x48\x83\xec.\x4c\x89\xc6\x48\x89\xd3\x48\x89\xcf\xe8....\xb9\x08\x00\x00\x00\xba\x08\x00\x00\x00\xe8....\x48\x85\xc0\x74.\x48\x89\x18\xb9\x01\x00\x00\x00\x48\x8d\x54\x24.\x48\x89\x0a\x48\x89\x42\x08\x48\x89\x4a\x10\x4c\x8d\x44\x24.\x49\xc7\x00\x00\x00\x00\x00\x48\x89\xf9\x49\x89\xf1(\xe8....)";
        let open = only(pe, re, "ways to open conversations")?;
        let m = Regex::new(re)?.captures(pe.bytes(open, 128).context("code")?).context(LOOKS)?.get(1).context("code")?.start();
        let show = calls(pe, open + m, open + m + 5).first().context(LOOKS)?.1;
        // That starts what is called this, by way of something in between.
        let mut starts = vec![];
        for f in pe.users_of(format!("{OF}lookup_private_channel<{OF}resolve_private_channel<{OF}show_private_channel>").as_bytes())? {
            for c in pe.callers(f)? {
                starts.push(pe.function_start(c)?)
            }
        }
        let (a, b) = pe.function_range(show)?;
        if pe.function_start(open)? != open || !pe.users_of_file("nav\\nav_core.rs")?.contains(&show) || !calls(pe, a, b).iter().any(|c| starts.contains(&c.1))
        {
            bail!("{WHAT}: {LOOKS}")
        }
        self.functions.push((0x8b0, open));
        Ok(())
    }
    /// ShowHiddenChannels: no button to open the chat on the rows of voice channels that can't be joined.
    pub fn chats(&mut self, pe: &Pe) -> Result<()> {
        let row = channel_row(pe)?.2;
        let (a, b) = pe.function_range(row)?;
        // cmp ax, 2; setne cl; cmp ax, 13; setne dl; ..; and cl, dl; jne no; cmp byte [rbp + there], 0; jne no; xor ecx, ecx; jmp; no: mov cl, 1
        let re = Regex::new(
            r"(?s-u)\x66\x83\xf8\x02\x0f\x95\xc1\x66\x83\xf8\x0d\x0f\x95\xc2.{0,40}?\x20\xd1\x75\x0d(\x80\xbd(..\x00\x00)\x00)\x75\x04\x31\xc9\xeb.\xb1\x01",
        )?;
        let code = pe.bytes(a, b - a).context("code")?;
        let [ref m] = re.captures_iter(code).collect::<Vec<_>>()[..] else { bail!("{WHAT}: the button to open the chat of a voice channel looks different") };
        let old = m.get(1).unwrap();
        self.values.push((0xdd8, int(&m[2]) as u64));
        self.calls.push(Call { at: a + old.start(), old: old.as_bytes().into(), to: row, with: With::Chat, place: 0 });
        Ok(())
    }
    /// ShowHiddenChannels: nothing on the right of the header of channels with a page of ours.
    pub fn header(&mut self, pe: &Pe) -> Result<()> {
        let (make, at) = toolbar(pe)?;
        // It starts with whether there's a channel (r8) and which (r9), and leaves everything out if there's none:
        // test r8b, 1; je; mov [..], r9
        let (a, b) = pe.function_range(make)?;
        let none = Regex::new(r"(?s-u)\x41\xf6\xc0\x01\x0f\x84....\x4c\x89")?;
        if none.find_iter(pe.bytes(a, (b - a).min(0x140)).context("code")?).count() != 1 {
            bail!("{WHAT}: the toolbar looks different")
        }
        self.calls.push(call(pe, at, make, With::Header, 0)?);
        Ok(())
    }
    /// KeepCurrentChannel: the page of friends, which has no channel.
    pub fn home(&mut self, pe: &Pe) -> Result<()> {
        let [make] = pe.users_of(b"friends-page")?[..] else { bail!("{WHAT}: the page of friends not found") };
        let [at] = pe.callers(make)?[..] else { bail!("{WHAT}: the page of friends looks different") };
        self.calls.push(call(pe, at, make, With::Home, 0)?);
        Ok(())
    }
    /// KeepCurrentChannel: whether it's the favorites that are open. What makes the header asks that before, so there's nothing to ask ourselves.
    pub fn favorites(&mut self, pe: &Pe) -> Result<()> {
        // It takes the workspace (rcx) and the app (rdx), finds what's open and returns a byte of it:
        // lea rax, [rdx+28h]; mov edx, [rcx+..]; mov r8d, [rcx+..]; mov rcx, rax; call; test rax, rax; je; ..; mov al, [rsi+..]
        let re = Regex::new(
            r"(?s-u)\x56\x57\x48\x83\xec\x48\x48\x8d\x42\x28\x8b\x91....\x44\x8b\x81....\x48\x89\xc1\xe8....\x48\x85\xc0\x74.\x48\x89\xc6\x48\x8b\x42\x18\x48\x8d\x7c\x24\x30\x48\x89\xf9\x48\x89\xf2\xff\x15....\x66\x0f\x6f\x07\x66\x0f\x74\x05....\x66\x0f\xd7\xc0\x3d\xff\xff\x00\x00\x75.\x8a\x86....\x48\x83\xc4\x48\x5f\x5e\xc3",
        )?;
        let [f] = pe.code_matches(&re)?[..] else { bail!("{WHAT}: what tells the favorites not found") };
        if pe.function_start(f)? != f {
            bail!("{WHAT}: what tells the favorites looks different")
        }
        let (a, b) = pe.function_range(toolbar(pe)?.1)?;
        let at: Vec<usize> = pe.callers(f)?.into_iter().filter(|c| (a..b).contains(c)).collect();
        if at.is_empty() {
            bail!("{WHAT}: the header doesn't ask about the favorites")
        }
        for c in at {
            self.calls.push(call(pe, c, f, With::Favorites, 0)?)
        }
        Ok(())
    }
    /// ShowHiddenChannels: no list of members and no button to follow for channels with a page of ours, and forums with one aren't shown as forums.
    pub fn bare(&mut self, pe: &Pe) -> Result<()> {
        let one = |re: &str, most: usize, what: &str| -> Result<usize> {
            let mut v = vec![];
            for at in pe.code_matches(&Regex::new(re)?)? {
                let (a, b) = pe.function_range(at)?;
                if b - a <= most {
                    v.push(a)
                }
            }
            let [f] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
            Ok(f)
        };
        // Not in threads (11, 12) or a voice channel's (19), nor in a thread (10) of some channels:
        // movzx ecx, word [rax + kind]; lea edx, [rcx - 11]; cmp edx, 2; jb; cmp ecx, 19; je; mov edi, 1; cmp ecx, 10; jne
        let members = one(
            r"(?s-u)\x0f\xb7\x88..\x00\x00\x8d\x51\xf5\x83\xfa\x02\x72.\x83\xf9\x13\x74.\xbf\x01\x00\x00\x00\x83\xf9\x0a\x75",
            0x200,
            "places that say who has a list of members",
        )?;
        // mov eax, [rax + kind]; add eax, -14; cmp ax, 3; setb
        let forum = one(r"(?s-u)\x8b\x80..\x00\x00\x83\xc0\xf2\x66\x83\xf8\x03.?\x0f\x92", 0xa0, "places that say what a forum is")?;
        let mut c = vec![];
        for (f, place) in [(members, 0), (forum, 1)] {
            let all = pe.callers(f)?;
            if !(1..=6).contains(&all.len()) {
                bail!("{WHAT}: {} callers of what says something about channels", all.len())
            }
            for at in all {
                c.push(call(pe, at, f, With::No, place)?)
            }
        }
        // Whether a channel can be followed: mov rcx, r8; call; nop; test al, al; je
        let [f] = pe.users_of(b"header-follow")?[..] else { bail!("{WHAT}: the button to follow looks different") };
        let (a, b) = pe.function_range(f)?;
        let m = Regex::new(r"(?s-u)\x4c\x89\xc1(\xe8....)\x90?\x84\xc0\x0f\x84")?;
        let m = m
            .captures(pe.bytes(a, (b - a).min(0x80)).context("code")?)
            .context("icons next to names: the button to follow looks different")?
            .get(1)
            .unwrap()
            .start();
        let [(at, to)] = calls(pe, a + m, a + m + 5)[..] else { bail!("{WHAT}: the button to follow looks different") };
        c.push(call(pe, at, to, With::No, 0)?);
        self.calls.extend(c);
        Ok(())
    }
    /// ViewIcons: avatars and banners on profiles that can be clicked.
    pub fn pictures(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: pictures on profiles look different";
        if !self.functions.iter().any(|f| f.0 == 0x9a0) {
            bail!("{WHAT}: how to add things to click not found")
        }
        let look = self.values.iter().find(|v| v.0 == 0x9c0).context(LOOKS)?.1;
        let one = |re: &str, d: &[u8]| -> Result<Vec<u64>> {
            let mut v: Vec<Vec<u64>> = Regex::new(re)?
                .captures_iter(d)
                .map(|m| m.iter().skip(1).flatten().map(|x| u32::from_le_bytes(x.as_bytes().try_into().unwrap()) as u64).collect())
                .collect();
            v.sort();
            v.dedup();
            let [x] = &v[..] else { bail!("{LOOKS}: {} {re}", v.len()) };
            Ok(x.clone())
        };
        let banners = pe.users_of(b"profile-banner-art")?;
        let [f] = pe.users_of(b"profile-avatar-face")?.into_iter().filter(|f| banners.contains(f)).collect::<Vec<_>>()[..] else { bail!("{LOOKS}") };
        let (a, b) = pe.function_range(f)?;
        let d = pe.bytes(a, b - a).context("code")?;
        // The kinds of profiles, in their order.
        if pe.find_rdata(b"PopoutModalPanelPreview")?.is_empty() {
            bail!("{WHAT}: kinds of profiles not found")
        }
        let kind = one(r"(?s-u)\x41\x8a\x94\x24(....)\x0f\xb6\xc2\x88\x85", d)?[0];
        // Whose it is: mov rax, [r12 + id]; lea rcx, "profile-avatar-wash". The default avatar is made from it: mov rdx, [r12 + id]
        let washes = pe.lea_refs_any(pe.find_rdata(b"profile-avatar-wash")?)?;
        let ids: Vec<&[u8]> =
            washes.iter().filter(|w| (a..b).contains(&w.0)).filter_map(|w| d[w.0 - a - 8..w.0 - a].strip_prefix(&[0x49, 0x8b, 0x84, 0x24])).collect();
        let Some(id) = ids.first().filter(|i| ids.iter().all(|x| x == *i)) else { bail!("{LOOKS}") };
        if memchr::memmem::find(d, &[&[0x49, 0x8b, 0x94, 0x24], *id].concat()).is_none() {
            bail!("{LOOKS}")
        }
        // The banner for the server: cmp dword [r12 + there], 2; je; cmp qword [r12 + banner], -1; je; lea rdx, [r12 + banner]; and the usual
        // one: mov r13, [r12 + banner]; test r13, r13; je; mov rbx, [r12 + length].
        let own = one(r"(?s-u)\x41\x83\xbc\x24(....)\x02\x74.\x49\x83\xbc\x24(....)\xff\x74.\x49\x8d\x94\x24(....)", d)?;
        let usual = one(r"(?s-u)\x4d\x8b\xac\x24(....)\x4d\x85\xed\x0f\x84....\x49\x8b\x9c\x24(....)", d)?;
        if own[1] != own[2] || usual[0] + 8 != usual[1] {
            bail!("{LOOKS}")
        }
        // Where each is put into its box: lea rdx, its name; .. mov rcx, rsi; call
        let mut found = vec![];
        for (name, place) in [(&b"profile-avatar-face"[..], 1), (b"profile-banner-art", 2)] {
            let adds = Regex::new(r"(?s-u)^\x48\x8d\x15.{4,60}?\x48\x8d\x95....\x48\x89\xf1(\xe8)")?;
            let v: Vec<usize> = pe
                .lea_refs_any(pe.find_rdata(name)?)?
                .into_iter()
                .map(|r| r.0)
                .filter(|r| (a..b).contains(r))
                .filter_map(|r| Some(r + adds.captures(&d[r - a..(r - a + 0x60).min(d.len())])?.get(1)?.start()))
                .collect();
            let [at] = v[..] else { bail!("{LOOKS}: {} {place}", v.len()) };
            found.push((at, calls(pe, at, at + 5).first().context(LOOKS)?.1, place));
        }
        // Both with the same function, which adds a child of the kind that draws itself, and returns the box: mov dword [..], 0ah; .. add
        let push = self.push.as_ref().context(LOOKS)?.0;
        let (x, y) = pe.function_range(found[0].1)?;
        if found[0].1 != found[1].1 || !calls(pe, x, y).iter().any(|c| c.1 == push) {
            bail!("{LOOKS}")
        }
        // Styles: mov rax, [rdx + 8]; mov rax, [rax + style]; then what's set; mov r8d, 88h. The same place as where the pointer's look is.
        let styles = |set: &str| -> Result<Vec<u64>> {
            let re = Regex::new(&format!(r"(?s-u)\x48\x8b\x42\x08\x48\x8b\x80....{set}\x41\xb8\x88\x00\x00\x00"))?;
            let mut v: Vec<u64> =
                pe.code_matches(&re)?.into_iter().filter_map(|m| Some(u32::from_le_bytes(re.captures(pe.bytes(m, 60)?)?[1].try_into().ok()?) as u64)).collect();
            v.sort();
            v.dedup();
            Ok(v)
        };
        if !styles(r"\xc6\x80(....)\x05")?.contains(&look) {
            bail!("{WHAT}: styles look different")
        }
        // 1 is said for flex, column and "absolute": the one that comes before the other two.
        let ones = styles(r"\xc6\x80(....)\x01")?;
        // 0 from the top and the left, which are the first and last of four; then come width and height, and both are all of it at once.
        let (zeros, all) =
            (styles(r"\x48\xc7\x80(....)\x00\x00\x00\x00")?, styles(r"\x48\xb9\x02\x00\x00\x00\x00\x00\x80\x3f\x48\x89\x88(....)\x48\x89\x88....")?);
        let ([free, flex, column], [top, left], [width]) = (&ones[..], &zeros[..], &all[..]) else {
            bail!("{WHAT}: styles look different: {ones:x?} {zeros:x?} {all:x?}")
        };
        if free + 2 != *flex || flex + 1 != *column || top + 24 != *left || left + 8 != *width {
            bail!("{WHAT}: styles look different: {ones:x?} {zeros:x?} {all:x?}")
        }
        self.values.extend([
            (0xd78, u32::from_le_bytes((*id).try_into()?) as u64),
            (0xd80, kind),
            (0xd88, usual[0]),
            (0xd90, own[0]),
            (0xd98, own[1]),
            (0xda0, *free),
            (0xda8, *top),
            (0xdb0, *left),
            (0xdb8, *width),
        ]);
        for (at, to, place) in found {
            self.calls.push(call(pe, at, to, With::Picture, place)?)
        }
        Ok(())
    }
    /// The pictures of direct messages: at the top, and where the messages start.
    pub fn open_pictures(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: pictures of direct messages look different";
        if !self.calls.iter().any(|c| matches!(c.with, With::Picture)) {
            bail!("{WHAT}: how to make pictures clickable not found")
        }
        let push = self.push.as_ref().context(LOOKS)?.0;
        // What adds a child to a box and returns that keeps the box, and does little else.
        let adds = |f: usize| pe.function_range(f).is_ok_and(|(a, b)| a == f && b - a < 0x100 && calls(pe, a, b).iter().any(|c| c.1 == push));
        // The first one after the name of the picture's box, which is said with its length: mov r8d, length
        let mut found = vec![];
        for (name, place, n) in [(&b"channel-header-avatar"[..], 3, 1), (b"dm-welcome-avatar", 4, 2)] {
            let mut size = vec![0x41, 0xb8];
            size.extend((name.len() as u32).to_le_bytes());
            let mut v = vec![];
            for (r, _) in pe.lea_refs_any(pe.find_rdata(name)?)? {
                if !pe.bytes(r, 24).is_some_and(|b| memchr::memmem::find(b, &size).is_some()) {
                    continue;
                }
                let (_, end) = pe.function_range(r)?;
                if let Some(c) = calls(pe, r, end).into_iter().find(|c| adds(c.1)) {
                    v.push(c)
                }
            }
            v.sort();
            v.dedup();
            if v.len() != n {
                bail!("{LOOKS}: {} {place}", v.len())
            }
            found.extend(v.into_iter().map(|c| (c, place)));
        }
        for ((at, to), place) in found {
            self.calls.push(call(pe, at, to, With::OpenPicture, place)?)
        }
        Ok(())
    }
    /// Avatars of who is typing, and how many more there are.
    pub fn avatars(&mut self, pe: &Pe) -> Result<()> {
        let has = |o: usize| self.functions.iter().find(|f| f.0 == o).map(|f| f.1);
        let (Some(text), Some(child), Some(ready), Some(memory), Some(_)) = (has(0x9a8), has(0x70), has(0x9d8), has(0x9e0), has(0x30)) else {
            bail!("{WHAT}: how to add texts not found")
        };
        let body = |f: usize| -> Result<&[u8]> {
            let (a, b) = pe.function_range(f)?;
            pe.bytes(a, b - a).context("code")
        };
        let one = |mut v: Vec<usize>, what: &str| -> Result<usize> {
            v.sort();
            v.dedup();
            let [x] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
            Ok(x)
        };
        // new avatar(result, Arc): mov rbx, [rdx]; lock inc [rbx]; ..; mov dword [rsi + ..], 2020202h; mov word [rsi + ..], 3ffh: no status, and the size.
        let set = Regex::new(r"(?s-u)\xc7\x86....\x02\x02\x02\x02\x66\xc7\x86(....)\xff\x03")?;
        let takes = Regex::new(r"(?s-u)\x48\x8b\x1a\xf0\x48\xff\x03\x0f\x8e")?;
        let new = one(
            pe.code_matches(&set)?
                .into_iter()
                .filter_map(|m| pe.function_start(m).ok())
                .filter(|f| body(*f).is_ok_and(|b| takes.is_match(&b[..b.len().min(0x60)])))
                .collect(),
            "ways to make an avatar",
        )?;
        let size = u32::from_le_bytes(set.captures(body(new)?).context("code")?[1].try_into()?) as u64 + 1;
        // lock dec [rbx]; jne; lea rcx, [..]; mov byte [..], 0; call: how it's given back.
        let back = Regex::new(r"(?s-u)\xf0\x48\xff\x0b\x75.\x48\x8d\x4d.\xc6\x45.\x00\xe8")?;
        let at = new + back.find(body(new)?).context("icons next to names: avatars look different")?.end() - 1;
        let free = calls(pe, at, at + 5).first().context("icons next to names: avatars look different")?.1;
        // The sizes, in pixels.
        let sizes: Vec<u8> = [16f32, 20., 24., 32., 40., 44., 48.].iter().flat_map(|f| f.to_le_bytes()).collect();
        if pe.lea_refs_any(pe.find_rdata(&sizes)?)?.is_empty() {
            bail!("{WHAT}: sizes of avatars not found")
        }
        // avatar to child(result, avatar): lea rcx, ..; mov r8d, 180h; call to copy; ..
        let copies = Regex::new(r"(?s-u)^.{8,20}\x48\x8d\x8c\x24....\x41\xb8(....)\xe8")?;
        let whole = |b: &[u8]| copies.captures(b).is_some_and(|c| (size..size + 9).contains(&(u32::from_le_bytes(c[1].try_into().unwrap()) as u64)));
        let add = one(
            pe.users_of(b"mana_gpui::components::avatar::Avatar")?
                .into_iter()
                .filter(|f| body(*f).is_ok_and(|b| b.len() < 0xc0 && whole(b)) && pe.callers(*f).is_ok_and(|c| c.len() > 20))
                .collect(),
            "ways to add an avatar",
        )?;
        // text(result, start, length): lea rcx, ..; call text; .. mov ecx, 98h; mov edx, 8; call memory
        let styled =
            Regex::new(r"(?s-u)\x48\x89\xce\x48\x8d\x4d.\xe8....(?:\x48\xc7\x45.\xff\xff\xff\xff){3}\xe8....\xb9.\x00\x00\x00\xba\x08\x00\x00\x00\xe8")?;
        let made = one(
            pe.code_matches(&styled)?
                .into_iter()
                .filter_map(|m| pe.function_start(m).ok())
                .filter(|f| pe.function_range(*f).is_ok_and(|(a, b)| calls(pe, a, b).iter().take(3).map(|c| c.1).eq([text, ready, memory])))
                .collect(),
            "ways to make a text",
        )?;
        // add text(result, box, text): takes 78h bytes from r8, and puts a child into the box.
        let takes = Regex::new(r"(?s-u)\x49\x8b\x40\x70\x48\x89\x45.\x41\x0f\x10\x40\x60")?;
        let put = one(
            pe.callers(child)?
                .into_iter()
                .filter_map(|c| pe.function_start(c).ok())
                .filter(|f| body(*f).is_ok_and(|b| b.len() < 0x120 && takes.is_match(b)))
                .collect(),
            "ways to add a text",
        )?;
        // The text styles: name, length, size, ..; whoever uses them is called by style(result, box, which).
        let names: Vec<usize> = pe
            .find_rdata(b"heading-xs/medium")?
            .into_iter()
            .flat_map(|n| pe.find_rdata(&[(pe.base + n).to_le_bytes(), 17usize.to_le_bytes()].concat()).unwrap_or_default())
            .collect();
        let small = |t: &usize| {
            let n = pe.u64_at(t + 13 * 40)?;
            pe.bytes(n.checked_sub(pe.base)?, 14)
                .filter(|n| *n == b"body-xs/medium" && pe.u64_at(t + 13 * 40 + 8) == Some(14) && pe.bytes(t + 13 * 40 + 16, 4) == Some(&12f32.to_le_bytes()))
        };
        let names: Vec<usize> = names.into_iter().filter(|t| small(t).is_some()).collect();
        // The one of code that's as large as "body-xs/normal" (which it is without one): the kind of font is behind the size, height, spacing and weight.
        let mono = |t: &usize| {
            (14..64).take_while(|i| pe.u64_at(t + i * 40).is_some_and(|n| n > pe.base) && pe.u64_at(t + i * 40 + 8).is_some_and(|l| (1..64).contains(&l))).find(
                |i| {
                    let (at, plain) = (t + i * 40, t + 12 * 40);
                    pe.u64_at(at + 8) == Some(14)
                        && pe.u64_at(at).and_then(|n| pe.bytes(n - pe.base, 14)) == Some(b"mono-md/normal")
                        && pe.bytes(at + 16, 14) == pe.bytes(plain + 16, 14)
                        && pe.bytes(at + 30, 1) != pe.bytes(plain + 30, 1)
                },
            )
        };
        let monos: Vec<Option<usize>> = names.iter().map(mono).collect();
        let mono = monos.first().copied().flatten().filter(|m| monos.iter().all(|x| *x == Some(*m))).unwrap_or(12);
        // mov di, r8w; ..; mov r8d, 88h; ..; mov r8d, edi; mov r9d, eax; call
        let style = Regex::new(r"(?s-u)\x66\x44\x89\xc7.*\x41\xb8\x88\x00\x00\x00.*\x41\x89\xf8\x41\x89\xc1(\xe8)")?;
        let mut styles = vec![];
        for (at, _) in pe.lea_refs_any(names)? {
            let by = pe.function_start(at)?;
            // It says so in the box's text style: call; nop; mov dword [rax + ..], 0; movss [rax + ..], xmm6
            let says = Regex::new(r"(?s-u)(\xe8)....\x90\xc7\x40.\x00\x00\x00\x00\xf3\x0f\x11\x70")?;
            let Some(says) = says.captures(body(by)?).map(|c| c.get(1).unwrap().start() + by).and_then(|at| Some(calls(pe, at, at + 5).first()?.1)) else {
                continue;
            };
            for c in pe.callers(by)? {
                let f = pe.function_start(c)?;
                if body(f)?.len() < 0x80 && style.captures(body(f)?).is_some_and(|m| f + m.get(1).unwrap().start() == c) && pe.callers(f)?.len() > 100 {
                    styles.push((f, says))
                }
            }
        }
        styles.sort();
        styles.dedup();
        let [(style, says)] = styles[..] else { bail!("{WHAT}: found {} text styles", styles.len()) };
        // colour(result, box, rgba): mov edi, r8d; ..; mov r8d, 88h; ..; call the text's style; nop; mov dword [rax + ..], 1; movups xmm0, ..; movups [rax + ..], xmm0
        let sets = Regex::new(r"(?s-u)^.{20,45}\x44\x89\xc7.*\x41\xb8\x88\x00\x00\x00.*(\xe8)....\x90\xc7\x80....\x01\x00\x00\x00\x0f\x10\x45.\x0f\x11\x80")?;
        let mut colors: Vec<(usize, usize)> = vec![];
        for c in pe.callers(says)? {
            let f = pe.function_start(c)?;
            let b = body(f)?;
            if b.len() < 0xa0 && sets.captures(b).is_some_and(|m| f + m.get(1).unwrap().start() == c) && !colors.iter().any(|x| x.1 == f) {
                colors.push((pe.callers(f)?.len(), f))
            }
        }
        // One for the text and one for what's behind it; the first is used by far the most.
        colors.sort();
        let color =
            colors.pop().filter(|c| c.0 > 100 && colors.last().is_none_or(|d| d.0 * 5 < c.0)).context("icons next to names: colours of texts not found")?.1;
        self.functions.extend([(0xa80, new), (0xa90, add), (0xa98, free), (0xaa0, made), (0xaa8, put), (0xab0, style), (0xab8, color)]);
        self.values.extend([(0xa88, size), (0x1008, mono as u64)]);
        // Without this, times move a bit as they count.
        match digits(pe, says) {
            Ok(f) => self.functions.push((0x8b8, f)),
            Err(e) => eprintln!("{WHAT}: digits of the same width: {e:#}"),
        }
        Ok(())
    }
    /// Avatars that overlap, each cut out where the next one is, like Discord has them next to each other.
    pub fn stacks(&mut self, pe: &Pe) -> Result<()> {
        if !self.functions.iter().any(|f| f.0 == 0xa80) || !self.functions.iter().any(|f| f.0 == 0x9a0) {
            bail!("{WHAT}: how to add avatars not found")
        }
        let body = |f: usize| -> Result<&[u8]> {
            let (a, b) = pe.function_range(f)?;
            pe.bytes(a, b - a).context("code")
        };
        let one = |mut v: Vec<usize>, what: &str| -> Result<usize> {
            v.sort();
            v.dedup();
            let [x] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
            Ok(x)
        };
        // stacked avatars to child(result, 98h bytes, source): lea rcx, ..; mov r8d, 98h; call to copy; ..
        let copies = Regex::new(r"(?s-u)^.{8,20}\x48\x8d\x8c\x24....\x41\xb8\x98\x00\x00\x00\xe8")?;
        let add = one(
            pe.users_of(b"mana_gpui::components::stacked_avatars::StackedAvatars")?
                .into_iter()
                .filter(|f| body(*f).is_ok_and(|b| b.len() < 0xc0 && copies.is_match(b)))
                .collect(),
            "ways to add avatars next to each other",
        )?;
        // Who does it like us: 0 at +91, +95 and +18, -1 at +20, an id at +28, ffh at +50, at most at +68, 0 at +70, +80 and +90, 0 and a size at +96.
        let made = Regex::new(
            r"(?s-u)\x31\xc0\x89\x82\x91\x00\x00\x00\x88\x82\x95\x00\x00\x00\x89\x42\x18\xc7\x42\x20\xff\xff\xff\xff\xc6\x42\x28..{20,40}\xc6\x42\x50\xff\x48\x89\x72\x68\x48\x89\x42\x70\x48\x89\x82\x80\x00\x00\x00\x88\x82\x90\x00\x00\x00\x66\xc7\x82\x96\x00\x00\x00\x00[\x00-\x03].{7,24}\xe8",
        )?;
        let like = pe.code_matches(&made)?;
        let [like] = like[..] else { bail!("{WHAT}: avatars next to each other look different") };
        if !calls(pe, like + 0x40, like + 0x80).iter().any(|c| c.1 == add) {
            bail!("{WHAT}: avatars next to each other look different")
        }
        // The sizes, and how far they overlap.
        let sizes: Vec<u8> = [16f32, 20., 24., 32., 4., 6., 8., 10.].iter().flat_map(|f| f.to_le_bytes()).collect();
        if pe.lea_refs_any(pe.find_rdata(&sizes)?)?.is_empty() {
            bail!("{WHAT}: sizes of avatars not found")
        }
        // One of them, from its picture (xmm0, xmm1) and name (xmm2, rcx): imul rax, rdx, 38h; mov rcx, ..; mov [list + rax + 30h], rcx; ..;
        // movups [list + rax + 20h], xmm2; movups [list + rax + 10h], xmm1; movups [list + rax], xmm0
        only(
            pe,
            r"(?s-u)\x48\x6b\xc2\x38\x48\x8b\x4d.\x49\x89\x4c\x04\x30\x0f\x28\x55.\x41\x0f\x11\x54\x04\x20\x41\x0f\x11\x4c\x04\x10\x41\x0f\x11\x04\x04",
            "lists of avatars",
        )?;
        // picture(result, text, size, app): mov rbx, r9; movaps xmm6, xmm2; mov rdi, rdx; mov rsi, rcx; ..; is there "://"? ..; mov byte [rsp + 30h], 0;
        // mov byte [rsp + 28h], 1; mov byte [rsp + 20h], 2; mov rcx, rsi; mov rdx, rbx; movaps xmm2, xmm6; movaps xmm3, xmm6; call
        let whole = Regex::new(
            r"(?s-u)^.{0,24}\x4c\x89\xcb\x0f\x28\xf2\x48\x89\xd7\x48\x89\xce.{1,60}\xba\x03\x00\x00\x00.{1,80}\xc6\x44\x24\x30\x00\xc6\x44\x24\x28\x01\xc6\x44\x24\x20\x02\x48\x89\xf1\x48\x89\xda\x0f\x28\xd6\x0f\x28\xde\xe8",
        )?;
        let near = pe.code_matches(&Regex::new(
            r"(?s-u)\xc6\x44\x24\x30\x00\xc6\x44\x24\x28\x01\xc6\x44\x24\x20\x02\x48\x89\xf1\x48\x89\xda\x0f\x28\xd6\x0f\x28\xde\xe8",
        )?)?;
        let picture = one(
            near.into_iter().filter_map(|m| pe.function_start(m).ok()).filter(|f| body(*f).is_ok_and(|b| b.len() < 0x100 && whole.is_match(b))).collect(),
            "ways to get a picture",
        )?;
        self.functions.extend([(0xd00, add), (0xd08, picture)]);
        Ok(())
    }
    /// What a server's tooltip has below the name.
    pub fn servers(&mut self, pe: &Pe) -> Result<()> {
        let has = |o: usize| self.functions.iter().find(|f| f.0 == o).map(|f| f.1);
        let (Some(new), Some(flex), Some(_), Some(_)) = (has(0x48), has(0x50), has(0xaa0), has(0x9e8)) else { bail!("{WHAT}: how to add texts not found") };
        let other = pe.users_of(b"guild-tooltip-sort")?;
        let [f] = pe.users_of(b"guild-tooltip-affinity-answers")?.into_iter().filter(|f| other.contains(f)).collect::<Vec<_>>()[..] else {
            bail!("{WHAT}: servers' tooltips not found")
        };
        let (a, b) = pe.function_range(f)?;
        let d = pe.bytes(a, b - a).context("code")?;
        // mov [rbp + ..], rdx; mov r15, rcx; ..; mov rax, [rbp + ..]; lea rsi, [rax + store]; mov r13, [rax + id]; ..; mov rdx, r13; call.
        // mov qword [r15], 0 for nothing; at the end mov rax, r15; and only pushes at the start.
        let takes = Regex::new(
            r"(?s-u)^((?:[\x50-\x57]|\x41[\x50-\x57])+)\x48\x81\xec.*?\x48\x89\x95(....).{0,8}\x49\x89\xcf.*?\x48\x8b\x85(....)\x48\x8d\x70.\x4c\x8b\x68(.)\x4c\x8d\x05.{4,16}\x48\x89\xf2\xe8.{4,24}?\x4c\x89\xea\xe8.*\x49\xc7\x07\x00\x00\x00\x00.*\x4c\x89\xf8.{8,40}\xc3",
        )?;
        let m = takes.captures(d).filter(|m| m[2] == m[3]).context("icons next to names: servers' tooltips look different")?;
        let mut n = 0;
        while n < 5 {
            n += 1 + (d[n] == 0x41) as usize
        }
        // A box, flex, and then that it's a column: mov byte [rax + ..], 1
        let c = calls(pe, a, b);
        let column = Regex::new(r"(?s-u)\x48\x8b\x80....\xc6\x80....\x01\x41\xb8\x88\x00\x00\x00")?;
        let mut columns: Vec<usize> = c
            .windows(3)
            .filter(|w| w[0].1 == new && w[1].1 == flex)
            .map(|w| w[2].1)
            .filter(|f| pe.function_range(*f).is_ok_and(|(a, b)| b - a < 0x80 && pe.bytes(a, b - a).is_some_and(|b| column.is_match(b))))
            .collect();
        columns.dedup();
        let ([column], true) = (&columns[..], n <= m[1].len()) else { bail!("{WHAT}: servers' tooltips look different") };
        self.functions.push((0xac0, *column));
        self.values.push((0xad0, m[4][0] as u64));
        self.server = Some((f, d[..n].into()));
        Ok(())
    }
    /// MemberCount above the list of members: where the list is drawn, how high its rows are, and where they're made.
    pub fn members(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: the list of members looks different";
        let has = |o: usize| self.functions.iter().find(|f| f.0 == o).map(|f| f.1);
        let (Some(flex), Some(center), Some(_), Some(_), Some(_), Some(_), Some(_), Some(_)) =
            (has(0x968), has(0x970), has(0x918), has(0x9d0), has(0x998), has(0xaa0), has(0xac0), has(0xf0))
        else {
            bail!("{WHAT}: how to add texts not found")
        };
        let [list] = pe.users_of(b"member-list-rows")?[..] else { bail!(LOOKS) };
        let code = |f: usize| -> Option<(usize, &[u8])> {
            let (a, b) = pe.function_range(f).ok()?;
            Some((a, pe.bytes(a, b - a)?))
        };
        // sub rsp, 48h; movaps [..], xmm7; movaps [..], xmm6; mov rax, [rcx]; cmp rdx, [rax + length]; jae; mov rax, [rax + heights]; movss xmm6, [rax + rdx * 4]
        let high =
            Regex::new(r"(?s-u)^(\x48\x83\xec\x48\x0f\x29\x7c\x24\x30)\x0f\x29\x74\x24\x20\x48\x8b\x01\x48\x3b\x50.\x73.\x48\x8b\x40.\xf3\x0f\x10\x34\x90")?;
        // mov rbx, [r13 + whether it's a server]; mov rax, [r13 + which]; mov [rbp + ..], rax
        let whose = Regex::new(r"(?s-u)\x49\x8b\x5d(.)\x49\x8b\x45(.)\x48\x89\x85(....)")?;
        // The list is given functions for the height of a row and for the row itself, each in a table: drop, size, alignment, then in three ways.
        let (mut heights, mut rows, mut states) = (vec![], vec![], vec![]);
        // add rsi, state; lea rcx, [rbp - ..]; call; jmp; xor esi, esi; mov rax, rsi
        let state = Regex::new(r"(?s-u)\x48\x81\xc6(....)\x48\x8d\x4d.\xe8....\xeb.\x31\xf6\x48\x89\xf0")?;
        let (a, b) = pe.function_range(list)?;
        for (_, w) in calls(pe, a, b) {
            let Some((at, d)) = code(w).filter(|c| c.1.len() < 0x200) else { continue };
            for i in 0..d.len().saturating_sub(7) {
                if d[i] & 0xfb != 0x48 || d[i + 1] != 0x8d || d[i + 2] & 0xc7 != 5 {
                    continue;
                }
                let table = (at + i + 7).wrapping_add_signed(int(&d[i + 3..i + 7]) as isize);
                let Some((f, d)) = pe.u64_at(table + 0x28).and_then(|f| code(f.checked_sub(pe.base)?)).filter(|c| c.1.len() < 0x200) else { continue };
                if let Some(m) = high.captures(d) {
                    heights.push((f, m[1].to_vec()));
                    continue;
                }
                if let Some(m) = state.captures(d) {
                    states.push(int(&m[1]) as u64);
                    continue;
                }
                for (_, one) in calls(pe, f, f + d.len()) {
                    let Some((a, d)) = code(one).filter(|c| c.1.len() < 0x200) else { continue };
                    for (at, row) in calls(pe, a, a + d.len()) {
                        if let Some(m) = code(row).filter(|c| c.1.len() > 0x1000).and_then(|c| whose.captures(c.1)) {
                            rows.push((at, row, m[1][0], m[2][0]))
                        }
                    }
                }
            }
        }
        for v in [heights.len(), rows.len()] {
            if v == 0 {
                bail!("{WHAT}: rows of the list of members not found")
            }
        }
        heights.dedup();
        rows.dedup();
        let ([height], &[(at, row, server, which)]) = (&heights[..], &rows[..]) else { bail!(LOOKS) };
        if which != server + 8 {
            bail!(LOOKS)
        }
        // mov rdi, [rbx + how many]; mov rax, [rbx + heights]; inc qword [rax]; je; ..; call: what it's drawn from is still in rbx there.
        let drawn = Regex::new(
            r"(?s-u)\x48\x8b\xbb....\x48\x8b\x83(....)\x48\xff\x00\x0f\x84....\x44\x8a\xab....(?:\x48\x89\x85....)*\xc6\x85....\x01\x48\x8d\x8d....\xe8",
        )?;
        let m = drawn.captures(pe.bytes(a, b - a).context("code")?).context(LOOKS)?;
        let starts = a + m.get(0).context("code")?.end() - 1;
        let to = calls(pe, starts, starts + 5).first().context(LOOKS)?.1;
        // Next to each other in what a box looks like: flex, row or column, items (centered); and 3 further where they are in the line.
        let (off, items) = (style(pe, flex)?, style(pe, center)?);
        if (off.1, items.1, items.0) != (1, 4, off.0 + 2) {
            bail!("{WHAT}: style looks different")
        }
        self.functions.push((0x1108, styled(pe, flex, items.0 + 3, 4)?));
        self.values.extend([(0x1128, server as u64), (0x1130, which as u64), (0x1138, int(&m[1]) as u64)]);
        // Without these it's right only when the list is opened.
        // mov rcx, [rax + for all]; mov [rbp + ..], rcx; mov byte [rbp + ..], 1; mov rcx, rax; call (rows and how many); nop; cmp rdi, rdx; jae; shl rdi, 4; mov rax, [rax + rdi + 8]
        let versions = only(
            pe,
            r"(?s-u)\x48\x8b\x88....\x48\x89\x8d....\xc6\x85....\x01\x48\x89\xc1\xe8....\x90\x48\x39\xd7\x0f\x83....\x48\xc1\xe7\x04\x48\x8b\x44\x38\x08",
            "which rows are new",
        );
        states.dedup();
        if let (&[state], Ok(at)) = (&states[..], versions) {
            let slice = calls(pe, at + 24, at + 29).first().and_then(|c| pe.bytes(c.1, 9));
            if slice == Some(b"\x48\x8b\x41\x08\x48\x8b\x51\x10\xc3") {
                self.values.extend([(0x1140, state), (0x1148, int(pe.bytes(at + 3, 4).context("code")?) as u64)])
            }
        }
        self.height = Some(height.clone());
        self.calls.push(call(pe, starts, to, With::Members, 0)?);
        self.calls.push(call(pe, at, row, With::Member, 0)?);
        Ok(())
    }
    /// UserVoiceShow: tooltips with more than a text, like those of servers.
    pub fn rich(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: tooltips look different";
        let has = |o: usize| self.functions.iter().find(|f| f.0 == o).map(|f| f.1);
        let (Some(tip), Some(_), Some(_), Some(_)) = (has(0x998), has(0x9e0), has(0xac0), has(0xd00)) else { bail!("{WHAT}: how to make tooltips not found") };
        self.lines()?;
        // tooltip(result, box, text, distance): lea r8, [rsp + 20h] (what it is); mov rcx, rsi; mov rdx, rdi; call
        let (a, b) = pe.function_range(tip)?;
        let (d, c) = (pe.bytes(a, b - a).context("code")?, calls(pe, a, b));
        let &[_, (at, make)] = &c[..] else { bail!(LOOKS) };
        if !d[..at - a].ends_with(b"\x4c\x8d\x44\x24\x20\x48\x89\xf1\x48\x89\xfa") {
            bail!(LOOKS)
        }
        // Servers' have three functions in what they ask for, one after the other, the second of them for what's in it: movups xmm2..4, [r..], [.. + 10h],
        // [.. + 20h]; movups [r9 + ..], xmm4, xmm3, xmm2. From there they go to what the tooltip is: movups xmm0, [r8 + ..]; movups [rsi + ..], xmm0; ..
        let int = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap());
        let one = |p: &str| -> Result<(usize, Vec<i32>)> {
            let (at, r) = (only(pe, p, "what's in tooltips")?, Regex::new(p)?);
            let m = r.captures(pe.bytes(at, 64).context("code")?).context(LOOKS)?;
            Ok((at, m.iter().skip(1).flatten().map(|m| int(m.as_bytes())).collect()))
        };
        let (_, from) = one(
            r"(?s-u)\x0f\x10[\x10-\x13\x16\x17]\x0f\x10[\x58-\x5b\x5d-\x5f]\x10\x0f\x10[\x60-\x63\x65-\x67]\x20\x41\x0f\x11\xa1(....)\x41\x0f\x11\x99(....)\x41\x0f\x11\x91(....)",
        )?;
        let (goes, m) = one(r"(?s-u)\x41\x0f\x10\x80(....)\x0f\x11\x86(....)\x41\x0f\x10\x80(....)\x0f\x11\x86(....)\x41\x0f\x10\x80(....)\x0f\x11\x86(....)")?;
        if [from[2], from[1], from[0]] != [m[0], m[2], m[4]] || m[3] != m[1] + 16 || m[5] != m[3] + 16 {
            bail!(LOOKS)
        }
        // Nothing, in a tooltip with only a text: mov qword [rsp + 20h + ..], 0
        let none = [&[0x48, 0xc7, 0x84, 0x24][..], &(0x20 + m[3]).to_le_bytes(), &[0; 4]].concat();
        if memchr::memmem::find(d, &none).is_none() {
            bail!(LOOKS)
        }
        // Both ways end in the same function.
        let (x, y) = pe.function_range(make)?;
        let ends: Vec<usize> = calls(pe, x, y).into_iter().map(|c| c.1).collect();
        let same = pe.callers(pe.function_start(goes)?)?.into_iter().any(|c| {
            pe.function_range(c).is_ok_and(|(x, y)| {
                y - x < 0x100 && calls(pe, x, y).iter().any(|c| ends.contains(&c.1) && pe.function_range(c.1).is_ok_and(|(a, b)| b - a > 0x800))
            })
        });
        if !same {
            bail!(LOOKS)
        }
        self.values.push((0x8c8, m[3] as u64));
        self.calls.push(call(pe, at, make, With::Inside, 0)?);
        Ok(())
    }
    /// The colours of mentions, for the channel in the tooltip of voice channels.
    pub fn mentions(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: mentions look different";
        let has = |o: usize| self.functions.iter().find(|f| f.0 == o).map(|f| f.1).or(self.values.iter().find(|v| v.0 == o).map(|v| v.1 as usize));
        let (Some(colour), true) = (has(0xe00), [0x8c8, 0x9b8, 0xde0, 0xdf8, 0xe38, 0xe40].iter().all(|o| has(*o).is_some())) else {
            bail!("{WHAT}: tooltips, colours or corners not found")
        };
        let one = |p: &str| -> Result<regex::bytes::Captures> {
            Ok(Regex::new(p)?.captures(pe.bytes(only(pe, p, "colours of mentions")?, 128).context("code")?).context(LOOKS)?)
        };
        let to = |at: usize| calls(pe, at, at + 5).first().map(|c| c.1);
        // The text of a mention: mov edx, [rdi + colour]; lea rdi, ..; mov rcx, rdi; call; lea rax, ..; cmp byte [rax - 4], 0 (whether it has one of its own); cmovne rdi, rax
        let p = r"(?s-u)\x8b\x97(....)\x48\x8d\x7c\x24.\x48\x89\xf9(\xe8)....\x48\x8d\x44\x24.\x80\x78\xfc\x00\x48\x0f\x45\xf8";
        let m = one(p)?;
        let (text, sets) = (int(&m[1]), only(pe, p, "colours of mentions")? + m.get(2).context("code")?.start());
        // What's behind all kinds of text: .. mov edx, [r14 + colour] ..; lea rcx, ..; call; jmp; and once more for one with a colour of its own: mov edx, [r14 + colour]
        let p = r"(?s-u)\x80\x7b.\x00\x74.\x41\x8b\x56.\xeb.\x41\x8b\x96(....)\xeb.\x41\x8b\x96....\xeb.\x80\x7b.\x00\x0f\x84....\x41\x8b\x96....\x48\x8d\x4c\x24.(\xe8)....\xeb.\x41\x8b\x96(....)\x48\x8d\x4c\x24.\xe8";
        let m = one(p)?;
        let (back, fills) = (int(&m[1]), only(pe, p, "colours of mentions")? + m.get(2).context("code")?.start());
        if text != back + 4 || int(&m[3]) != back || to(sets) != Some(colour) || to(fills) != Some(colour) {
            bail!("{LOOKS}: {text:x} {back:x}")
        }
        self.values.extend([(0xcf0, text as u64), (0xcf8, back as u64)]);
        Ok(())
    }
    /// How long somebody has been in a voice channel, on their card there.
    pub fn times(&mut self, pe: &Pe) -> Result<()> {
        const LOOKS: &str = "icons next to names: cards of people in voice channels look different";
        if !self.functions.iter().any(|f| f.0 == 0xac0) || !self.functions.iter().any(|f| f.0 == 0x9d0) {
            bail!("{WHAT}: how to add texts not found")
        }
        let body = |f: usize| -> Result<(usize, usize, &[u8])> {
            let (a, b) = pe.function_range(f)?;
            Ok((a, b, pe.bytes(a, b - a).context("code")?))
        };
        let single = |mut v: Vec<usize>| -> Result<usize> {
            v.sort();
            v.dedup();
            let [x] = v[..] else { bail!("{LOOKS}: {}", v.len()) };
            Ok(x)
        };
        let int = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap()) as i64 as u64;
        let other = pe.users_of(b"voice-user-popout-sections")?;
        let card = single(pe.users_of(b"voice-user-popout-card")?.into_iter().filter(|f| other.contains(f)).collect())?;
        // card = card.child(top).child(rest, in r12, if any): mov rcx, [..]; mov rdx, rax; call; nop; ..; mov rcx, rax; mov rdx, r12; call
        let top = Regex::new(r"(?s-u)\x48\x8b\x8d....\x48\x89\xc2(\xe8)....\x90(?:\xc6\x85....[\x00\x01]){1,3}\x48\x89\xc1\x4c\x89\xe2\xe8")?;
        let (a, _, d) = body(card)?;
        let top = a + single(top.captures_iter(d).map(|m| m.get(1).unwrap().start()).collect())?;
        // Who makes it: with the user's id first, and what that needs to draw with.
        let maker = single(pe.callers(card)?.into_iter().filter_map(|c| pe.function_start(c).ok()).collect())?;
        let (a, b, d) = body(maker)?;
        let who = Regex::new(
            r"(?s-u)\x48\x8d\x95....\x48\x8b\x85(....)\x48\x89\x02\x48\x8b\x85....\x48\x89\x42\x08\x48\x8b\x85....\x48\x89\x42\x10\xc6\x85....\x01\x48\x8d\x8d....\x4c\x8d\x85(....)\x4d\x89\xe1\xe8",
        )?;
        let who = who.captures(d).context(LOOKS)?;
        // The times: mov [rdx + 30h], rdi (window); mov [rdx + 38h], r12 (app); ..; call
        let clock = single(pe.users_of(b"voice-user-popout-clock")?)?;
        let clocks: Vec<usize> = pe.callers(clock)?.into_iter().filter_map(|c| pe.function_start(c).ok()).collect();
        let at = single(calls(pe, a, b).into_iter().filter(|c| clocks.contains(&c.1)).map(|c| c.0).collect())?;
        let given = Regex::new(r"(?s-u)\x48\x89\x7a\x30\x4c\x89\x62\x38\xc6\x85....\x01\x48\x8d\x8d....$")?;
        if at - a < 64 || !given.is_match(&d[at - a - 64..at - a]) {
            bail!(LOOKS)
        }
        // Each: mov rbx, rdx; ..; an id made of a text and a number; ..; r14 the window; rbx the app; ..;
        // [rsp + 28h], rbx; [rsp + 20h], r14; r8 when it was; r9 paused; call; ..; seconds * 1000, if there are any (al)
        let each = Regex::new(
            r"(?s-u)\x48\x89\xd3.*\xc6\x45(.)\x18\x48\x8d\x05....\x48\x89\x45.\x48\xc7\x45.\x17\x00\x00\x00\x48\x89\x55.\xc6\x45(.)\x05\x4c\x8b\x73\x30\x48\x8b\x5b\x38.*\x48\x89\x5c\x24\x28\x4c\x89\x74\x24\x20\x49\x89\xf8\x45\x89\xf9(\xe8)....\x90\x48\x89\xc3\x49\x89\xd6.{4,24}\x49\x69\xc6\xe8\x03\x00\x00.{0,4}\xf6\xc3\x01",
        )?;
        let (c, _, e) = body(clock)?;
        let each = each.captures(e).filter(|m| m[1][0].wrapping_sub(m[2][0]) == 0x10).context(LOOKS)?;
        let tick = c + each.get(3).unwrap().start();
        let tick = calls(pe, tick, tick + 5).first().context(LOOKS)?.1;
        // Nothing to show: cmp cl, 0ffh; jne; mov qword [r12], -1. Asked by somebody the maker asks.
        let bare = only(pe, r"(?s-u)\x80\xf9\xff\x75.\x49\xc7\x04\x24\xff\xff\xff\xff\x48\x8d\x4d.\xe8", "cards of people in voice channels")? + 3;
        let asks = single(pe.callers(pe.function_start(bare)?)?.into_iter().filter_map(|c| pe.function_start(c).ok()).collect())?;
        if !calls(pe, a, b).iter().any(|c| c.1 == asks) {
            bail!(LOOKS)
        }
        let to = |at: usize| Some(calls(pe, at, at + 5).first()?.1);
        let two = [call(pe, at, to(at).context(LOOKS)?, With::Clock, 0)?, call(pe, top, to(top).context(LOOKS)?, With::Card, 0)?];
        self.functions.push((0xae8, tick));
        self.values.extend([(0xad8, int(&who[1])), (0xae0, int(&who[2]))]);
        self.bare = Some((bare, pe.bytes(bare, 2).context("code")?.into()));
        self.calls.extend(two);
        Ok(())
    }
    /// Icons that Discord doesn't have.
    pub fn own_icons(&mut self, pe: &Pe) -> Result<()> {
        let mut names: Vec<_> = self.numbers.iter().filter(|n| shapes::PLATFORMS.iter().all(|p| p.0 != n.0)).collect();
        names.sort_by_key(|n| n.1);
        let names: Vec<String> = names.into_iter().map(|n| n.0.clone()).collect();
        self.shapes = Some(shapes::find(pe, &names)?);
        Ok(())
    }
    /// The names in the member list.
    pub fn names(&mut self, pe: &Pe) -> Result<()> {
        // A list with room for one 32-byte child inside: "if full, grow", then append.
        let push = only(
            pe,
            r"(?s-u)\x55\x56\x57\x53\x48\x83\xec.\x48\x8d\x6c\x24.\x48\xc7\x45.\xfe\xff\xff\xff\x48\x89\xce\x48\x8d\x99....\x48\x8b\x81....\x48\x83\xf8\x02\x48\x8b\x89....\x48\x0f\x42\xc8\x41\xb8\x01\x00\x00\x00\x4c\x0f\x43\xc0\x4c\x39\xc1\x75",
            "functions that add a child",
        )?;
        // They are made by the function that knows role gradients, called from the rows.
        let rows = pe.users_of(b"member-row")?;
        let mut names = vec![];
        for to in pe.users_of(b"member-role-name-gradient")? {
            for at in pe.callers(to)? {
                if pe.function_start(at).is_ok_and(|s| rows.contains(&s)) {
                    names.push(call(pe, at, to, With::Name, MEMBERS)?)
                }
            }
        }
        if names.is_empty() {
            bail!("{WHAT}: member rows not found")
        }
        // Some code has a list with more icons than the rest; what most agree on is the client's.
        let lists = pe.icon_names()?;
        let list = lists.iter().max_by_key(|a| lists.iter().filter(|b| a == b).count()).context("icons next to names: no list of icons")?;
        self.numbers = list.iter().enumerate().map(|(i, n)| (n.clone(), i as u16)).collect();
        // The platforms are Discord's own icons, unless it takes ours.
        for (name, like, ..) in shapes::PLATFORMS {
            if let Some(n) = self.numbers.get(like).copied() {
                self.numbers.insert(name.into(), n);
            }
        }
        self.push = Some((push, pe.bytes(push, 8).context("code")?.into()));
        self.calls.extend(names);
        Ok(())
    }

    pub const LEN: usize = LEN;
    pub const CODE: usize = CODE;
    /// Cards for people in voice channels who have nothing else to show: jne to where there is something, always.
    pub fn cards(&self) -> Vec<Patch> {
        self.bare.iter().map(|(at, old)| Patch { what: WHAT.into(), rva: *at, old: old.clone(), new: vec![0xeb, old[1]] }).collect()
    }
    pub fn changes(&self) -> usize {
        self.calls.len() + self.push.is_some() as usize + self.server.is_some() as usize
    }
    /// The bytes to write at `at`, and the patches, for a Discord loaded at `base`.
    pub fn place(&self, base: usize, at: usize) -> Result<(Vec<u8>, Vec<Patch>)> {
        let mut b = code().to_vec();
        let rel = |to: usize, from: usize| -> Result<[u8; 4]> { Ok(i32::try_from(to as i64 - from as i64)?.to_le_bytes()) };
        let entry = |p: *const u8| at + addr(p) - addr(&raw const cute_cave);
        let patch = |rva: usize, old: &[u8], op: u8, to: usize| -> Result<Patch> {
            let mut new = vec![op];
            new.extend(rel(to, base + rva + 5)?);
            new.resize(old.len(), 0x90);
            Ok(Patch { what: WHAT.into(), rva, old: old.into(), new })
        };
        let (mut p, mut data) = (vec![], self.values.clone());
        data.extend(self.functions.iter().map(|(o, f)| (*o, (base + f) as u64)));
        for (on, to, with) in [
            (&self.push, 0, &raw const cute_cave_push),
            (&self.server, 0xac8, &raw const cute_cave_server),
            (&self.height, 0x1120, &raw const cute_cave_height),
        ] {
            let Some((push, start)) = on else { continue };
            // Its first bytes, then on to the rest of it.
            b.resize(b.len().next_multiple_of(16), 0xcc);
            data.push((to, (at + b.len()) as u64));
            b.extend(start);
            b.push(0xe9);
            let next = at + b.len() + 4;
            b.extend(rel(base + push + start.len(), next)?);
            p.push(patch(*push, start, 0xe9, entry(with))?);
        }
        for c in &self.calls {
            b.resize(b.len().next_multiple_of(16), 0xcc);
            let s = at + b.len();
            let with = match c.with {
                With::Name => &raw const cute_cave_name,
                With::Row => &raw const cute_cave_row,
                With::EndOfRow => &raw const cute_cave_end_of_row,
                With::TextRow => &raw const cute_cave_text_row,
                With::TextLine => &raw const cute_cave_text_line,
                With::Reason => &raw const cute_cave_reason,
                With::Message => &raw const cute_cave_message,
                With::Dm => &raw const cute_cave_dm,
                With::Profile => &raw const cute_cave_profile,
                With::Look => &raw const cute_cave_look,
                With::Clock => &raw const cute_cave_clock,
                With::Card => &raw const cute_cave_card,
                With::Tagged => &raw const cute_cave_tagged,
                With::Badges => &raw const cute_cave_badges,
                With::Account => &raw const cute_cave_account,
                With::SmallName => &raw const cute_cave_small_name,
                With::SmallBadges => &raw const cute_cave_small_badges,
                With::Embed => &raw const cute_cave_embed,
                With::Picture => &raw const cute_cave_picture,
                With::OpenPicture => &raw const cute_cave_open_picture,
                With::Panel => &raw const cute_cave_panel,
                With::Friend => &raw const cute_cave_friend,
                With::Kind => &raw const cute_cave_kind,
                With::Chat => &raw const cute_cave_chat,
                With::No => &raw const cute_cave_no,
                With::Header => &raw const cute_cave_header,
                With::Home => &raw const cute_cave_home,
                With::Favorites => &raw const cute_cave_favorites,
                With::Go => &raw const cute_cave_go,
                With::Inside => &raw const cute_cave_inside,
                With::Members => &raw const cute_cave_members,
                With::Member => &raw const cute_cave_member,
            };
            if matches!(c.with, With::Reason) {
                p.push(patch(c.at, &c.old, 0xe8, entry(with))?);
                continue;
            }
            // lea r11, [to]; mov r10d, place; jmp with
            b.extend([0x4c, 0x8d, 0x1d]);
            b.extend(rel(base + c.to, s + 7)?);
            b.extend([0x41, 0xba, c.place, 0, 0, 0, 0xe9]);
            b.extend(rel(entry(with), s + 18)?);
            p.push(patch(c.at, &c.old, 0xe8, s)?);
        }
        if b.len() > CODE {
            bail!("{WHAT}: too much code")
        }
        b.resize(LEN, 0);
        // Where our things are "in the source code", their name, and the colour of the dots.
        const NAME: &[u8; 15] = b"cutecord-typing";
        data.extend([(0xa0, (at + CODE + 0xc0) as u64), (0xa8, NAME.len() as u64), (0xb0, 1 | 1 << 32)]);
        // What a handler can do: drop (nothing to), size, alignment, and to be called, in three ways. And what a child that
        // draws itself can do: those three, say what's in it, draw, draw for the last time, and forget.
        let ours = |p: *const u8| entry(p) as u64;
        let (click, draw) = (ours(&raw const cute_cave_click), ours(&raw const cute_cave_draw));
        data.extend(
            [
                0,
                8,
                8,
                click,
                click,
                click,
                ours(&raw const cute_cave_gone),
                32,
                8,
                ours(&raw const cute_cave_tree),
                draw,
                draw,
                ours(&raw const cute_cave_nothing),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, v)| (0xa00 + i * 8, v)),
        );
        let nothing = ours(&raw const cute_cave_nothing);
        data.extend([0, 8, 8, nothing, nothing, nothing].into_iter().enumerate().map(|(i, v)| (0xd10 + i * 8, v)));
        let view = ours(&raw const cute_cave_view);
        data.extend([0, 16, 8, view, view, view].into_iter().enumerate().map(|(i, v)| (0xd48 + i * 8, v)));
        let who = ours(&raw const cute_cave_who);
        data.extend([0, 8, 8, who, who, who].into_iter().enumerate().map(|(i, v)| (0x8d0 + i * 8, v)));
        for (o, v) in data {
            b[CODE + o..][..8].copy_from_slice(&v.to_le_bytes())
        }
        b[CODE + 0xc0..][..NAME.len()].copy_from_slice(NAME);
        for (i, v) in [0f32, 0., 0.65, 1.].iter().enumerate() {
            b[CODE + 0x90 + i * 4..][..4].copy_from_slice(&v.to_le_bytes())
        }
        Ok((b, p))
    }
}

/// An icon's colour as it is in the table, with what it does.
fn look(x: &Icon) -> u32 {
    let does = shapes::PLATFORMS.iter().position(|p| p.0 == x.name).map_or(0xff, |i| i as u32 + 1);
    if x.places == 0 {
        return if *x == BARE_PAGE { BARE } else { CLOSED };
    }
    if x.name == "EyeSlash" {
        return HIDDEN;
    }
    if x.color != PLAIN {
        x.color << 8 | does
    } else if x.places & (MEMBERS | DMS | MESSAGES | PROFILE) != 0 {
        VOICE
    } else {
        0
    }
}

/// Who is typing in a channel: the text that says so, the addresses of avatars, how many more there are, and what to show.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Typing {
    pub channel: u64,
    pub text: String,
    pub avatars: Vec<String>,
    pub more: usize,
    pub show: u16,
}
/// What the tooltip about a voice channel says: all of it as text, and in Vencord's look what kind of channel it is, its name, whether it's locked, the
/// addresses of who is there, and how many more there are.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Room {
    pub text: String,
    pub title: String,
    pub name: String,
    /// The name as a mention has it, without the server's.
    pub channel: String,
    pub icon: &'static str,
    pub locked: bool,
    pub avatars: Vec<String>,
    pub more: usize,
}
/// That as `cute_cave_people` reads it.
fn people(t: &Typing) -> Vec<u8> {
    let more = if t.more > 0 { format!("+{}", t.more) } else { String::new() };
    several([&t.text, &more].into_iter().chain(&t.avatars))
}
/// Texts, each after its length.
fn several<'a>(t: impl IntoIterator<Item = &'a String>) -> Vec<u8> {
    t.into_iter().flat_map(|t| [&(t.len() as u32).to_le_bytes(), t.as_bytes()].concat()).collect()
}

/// The table in Discord's memory.
pub struct Table {
    process: *mut c_void,
    base: usize,
    at: usize,
    numbers: HashMap<String, u16>,
    rows: HashMap<u64, usize>,
    used: Vec<u64>,
    plugins: Vec<bool>,
    texts: Texts,
    counts: HashMap<u64, Option<(Option<u64>, u64)>>,
    lists: HashMap<u64, Option<[String; 3]>>,
    listing: Option<(bool, bool)>,
    /// Whether channels can look like mentions.
    mentions: bool,
    /// How many friend requests have had a date, if there's a place for them.
    dates: Option<usize>,
    /// Whether the voice panel has a timer of its own.
    pub panel: bool,
    joins: bool,
    calls: bool,
    profiles: bool,
    popouts: bool,
    messages: bool,
    covers: bool,
}
/// The texts in Discord's memory, by what they are about: their places and what they say; and where the next one goes.
#[derive(Default)]
struct Texts {
    all: HashMap<u64, (usize, Vec<u8>)>,
    half: usize,
    used: usize,
}
impl Texts {
    /// What to write where (from `SLOTS`) for a place to say something, if there's room: first the text, then where it is.
    fn put(&mut self, place: usize, text: &[u8]) -> Option<Vec<(usize, Vec<u8>)>> {
        if text.is_empty() {
            return Some(vec![(place * 4, vec![0; 4])]);
        }
        let (at, n) = (TEXTS * 4 + self.half * HALF + self.used, (text.len() + 4).next_multiple_of(8));
        if self.used + n > HALF {
            return None;
        }
        self.used += n;
        Some(vec![(at, [&(text.len() as u32).to_le_bytes(), text].concat()), (place * 4, (at as u32).to_le_bytes().into())])
    }
    #[cfg(test)]
    fn set(&mut self, id: u64, text: &str) -> Vec<(usize, Vec<u8>)> {
        self.put_in(id, text.into())
    }
    fn put_in(&mut self, id: u64, text: Vec<u8>) -> Vec<(usize, Vec<u8>)> {
        let next = FIXED.len() + 1 + self.all.len();
        if self.all.get(&id).map_or(text.is_empty() || next >= TEXTS, |x| x.1 == text) {
            return vec![];
        }
        let x = self.all.entry(id).or_insert((next, vec![]));
        x.1 = text.clone();
        let place = x.0;
        self.put(place, &text).unwrap_or_else(|| {
            self.half ^= 1;
            self.used = 0;
            self.start()
        })
    }
    /// Everything, into the half that's next.
    fn start(&mut self) -> Vec<(usize, Vec<u8>)> {
        let all: Vec<_> = FIXED.iter().enumerate().map(|(i, t)| (i + 1, t.as_bytes().to_vec())).chain(self.all.values().cloned()).collect();
        all.into_iter().flat_map(|(i, t)| self.put(i, &t).unwrap_or_else(|| vec![(i * 4, vec![0; 4])])).collect()
    }
}
unsafe impl Send for Table {}
impl Table {
    pub fn new(process: *mut c_void, at: usize, c: &Cave) -> Self {
        Self {
            process,
            base: at,
            at: at + TABLE,
            numbers: c.numbers.clone(),
            rows: HashMap::new(),
            used: vec![0; ROWS],
            plugins: vec![],
            texts: Texts::default(),
            counts: HashMap::new(),
            lists: HashMap::new(),
            listing: None,
            mentions: c.values.iter().any(|v| v.0 == 0xcf0),
            dates: c.values.iter().any(|v| v.0 == 0x1000).then_some(0),
            panel: c.calls.iter().any(|c| matches!(c.with, With::Panel)),
            joins: c.calls.iter().any(|c| matches!(c.with, With::Go)),
            calls: c.functions.iter().any(|f| f.0 == 8),
            profiles: c.functions.iter().any(|f| f.0 == 0x908),
            popouts: c.functions.iter().any(|f| f.0 == 0x880),
            messages: c.functions.iter().any(|f| f.0 == 0x8b0),
            covers: c.calls.iter().any(|c| matches!(c.with, With::Picture)),
        }
        .start()
    }
    fn start(mut self) -> Self {
        let t = self.texts.start();
        self.say(t);
        self
    }
    fn say(&self, t: Vec<(usize, Vec<u8>)>) {
        for (at, b) in t {
            self.write(self.base + SLOTS + at, &b)
        }
    }
    /// What icons about a voice channel say when they're pointed at.
    pub fn room(&mut self, about: u64, r: &Room) {
        let icon = self
            .numbers
            .get(if r.locked { "VoiceLock" } else { "VoiceNormal" })
            .map_or(vec![], |n| (*n as u64 | 18 << 24 | (VOICE as u64) << 32).to_le_bytes().to_vec());
        let more = if r.more > 0 { format!("+{}", r.more) } else { String::new() };
        // Without the icon it's still a mention.
        let (name, mention) =
            if self.mentions { (&r.channel, self.numbers.get(r.icon).map_or(0, |n| *n as u64 | 14 << 24).to_le_bytes().to_vec()) } else { (&r.name, vec![]) };
        let all = [r.text.as_bytes(), r.title.as_bytes(), name.as_bytes(), &mention, &icon, more.as_bytes()]
            .into_iter()
            .chain(r.avatars.iter().map(|a| a.as_bytes()));
        let t = self.texts.put_in(about, if r.text.is_empty() { vec![] } else { all.flat_map(|t| [&(t.len() as u32).to_le_bytes(), t].concat()).collect() });
        self.say(t)
    }
    /// The thread that hears about clicks.
    pub fn listener(&self, thread: u32) {
        self.write(self.base + CODE + 0x9f0, &thread.to_le_bytes())
    }
    /// Discord took our own icons, the first with this number.
    pub fn number(&self, name: &str) -> Option<u16> {
        self.numbers.get(name).copied()
    }
    pub fn own_icons(&mut self, first: usize) {
        for (i, x) in shapes::all().enumerate() {
            self.numbers.insert(x.0.into(), (first + i) as u16);
        }
    }
    /// Where an id's row is or will be: close to where its hash points, so that the code finds it.
    fn row(&mut self, id: u64) -> Option<usize> {
        if let Some(r) = self.rows.get(&id) {
            return Some(*r);
        }
        let h = (id.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50) as usize;
        let r = (0..32).map(|i| (h + i) % ROWS).find(|r| self.used[*r] == 0)?;
        self.used[r] = id;
        self.rows.insert(id, r);
        Some(r)
    }
    fn write(&self, at: usize, b: &[u8]) {
        unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory(self.process, at as _, b.as_ptr() as _, b.len(), std::ptr::null_mut());
        }
    }
    /// The channels where somebody is typing, and what their rows show.
    pub fn typing(&mut self, all: &[Typing]) {
        let all = &all[..all.len().min(MOST)];
        let what: Vec<u8> = all
            .iter()
            .flat_map(|t| {
                let about = t.channel | 1 << 63; // the channel's own number is for who's in there
                let w = self.texts.put_in(about, people(t));
                self.say(w);
                // Without room for a text there are always dots.
                self.texts.all.get(&about).map_or(TYPING_DOTS, |x| x.0 as u16 | t.show).to_le_bytes()
            })
            .collect();
        self.write(self.base + PEOPLE, &what);
        let ids: Vec<u64> = all.iter().map(|t| t.channel).collect();
        self.write(self.base + TYPING, &std::iter::once(ids.len() as u64).chain(ids).flat_map(u64::to_le_bytes).collect::<Vec<_>>());
    }
    /// How many members of a server are online, if that's known, and how many it has, for its tooltip.
    pub fn count(&mut self, guild: u64, n: Option<(Option<u64>, u64)>) {
        if self.counts.get(&guild).copied().unwrap_or(None) == n {
            return;
        }
        self.counts.insert(guild, n);
        let id = guild | 1 << 62;
        let Some((online, all)) = n else { return self.set(id, &[], None, 0) };
        let w = self.texts.put_in(id, several(&[online.map_or("?".into(), compact), compact(all)]));
        self.say(w);
        self.set(
            id,
            &[Icon { name: "disc", places: SERVER, size: 18, color: 0x45a366 }, Icon { name: "ring", places: SERVER, size: 15, color: 0x80848e }],
            Some(id),
            0,
        );
    }
    /// Whether lists of members say how many there are, and who is in voice; whether that changed.
    pub fn listing(&mut self, how: (bool, bool)) -> bool {
        self.listing.replace(how) != Some(how)
    }
    /// The same above its list of members: online (or "?"), all, and in voice channels if there's anybody.
    pub fn listed(&mut self, guild: u64, n: Option<[String; 3]>) {
        if self.lists.get(&guild).unwrap_or(&None) == &n {
            return;
        }
        let id = guild | 3 << 61;
        if let Some([online, all, voice]) = &n {
            let mut t = vec![online.clone(), format!("{online} online in this channel"), all.clone(), format!("{all} total server members")];
            let mut icons =
                vec![Icon { name: "disc", places: SERVER, size: 18, color: 0x45a366 }, Icon { name: "ring", places: SERVER, size: 15, color: 0x80848e }];
            if !voice.is_empty() {
                t.extend([voice.clone(), format!("{voice} members in voice")]);
                icons.push(Icon { name: "mic", places: SERVER, size: 15, color: 0x80848e })
            }
            // What doesn't fit starts another line. A digit is about 9.5 pixels wide, a comma 4.
            let (mut x, mut lines) = (0., 1);
            for (i, n) in icons.iter_mut().zip(t.iter().step_by(2)) {
                let w = i.size as f32 + 8. + n.chars().map(|c| if c == ',' { 4. } else { 9.5 }).sum::<f32>();
                if x > 0. && x + 14. + w > LISTED {
                    i.places |= 1;
                    lines += 1;
                    x = w
                } else {
                    x += w + if x > 0. { 14. } else { 0. }
                }
            }
            let w = self.texts.put_in(id, several(&t));
            self.say(w);
            let new = t.iter().flat_map(|t| t.bytes()).fold(1u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193)).max(1);
            self.put(id, &icons, Some(id), 16 + lines * 20 + (lines - 1) * 14, new);
        } else {
            self.set(id, &[], None, 0)
        }
        self.lists.insert(guild, n);
    }
    /// SortFriendRequests: when somebody's friend request was sent, or that there's none anymore. Whether its row shows that now.
    pub fn date(&mut self, user: u64, since: Option<u64>) -> bool {
        // Bits that no id has.
        let id = user | 3 << 62;
        let (known, Some(n)) = (self.rows.contains_key(&id), self.dates) else { return false };
        let Some(since) = since.filter(|_| user != 0) else {
            self.set(id, &[], None, 0);
            return false;
        };
        // The table is for others, too.
        if !known && n >= 512 {
            return false;
        }
        let w = self.texts.put_in(id, several(&[crate::server::day(since), crate::server::moment(since, "F").unwrap_or_default()]));
        self.say(w);
        self.set(id, &[], Some(id), since as u32);
        let shown = self.rows.contains_key(&id) && self.texts.all.contains_key(&id);
        if shown && !known {
            self.dates = Some(n + 1)
        }
        shown
    }
    /// One in this process with a place for dates.
    #[cfg(test)]
    pub fn dated(at: usize) -> Self {
        Self::new(
            unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() },
            if at != 0 { at } else { vec![0u8; LEN].leak().as_ptr() as usize },
            &Cave { values: vec![(0x1000, 0)], ..Default::default() },
        )
    }
    /// One in this process that can mark channels, and whether a click on one opens it instead of joining.
    #[cfg(test)]
    pub fn locks(at: usize) -> Self {
        Self::new(
            unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() },
            at,
            &Cave { numbers: [("Lock".to_string(), 1u16)].into(), ..Default::default() },
        )
    }
    #[cfg(test)]
    pub fn opens(&self, id: u64) -> bool {
        self.rows.get(&id).is_some_and(|r| {
            let row = unsafe { std::slice::from_raw_parts((self.at + r * ROW) as *const u8, ROW) };
            row[8..112].chunks(8).any(|c| c[0] != 0 && c[4] == CLOSED as u8)
        })
    }
    /// One in this process that can open conversations.
    #[cfg(test)]
    pub fn talking() -> Self {
        Self::new(
            unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() },
            vec![0u8; LEN].leak().as_ptr() as usize,
            &Cave { functions: vec![(0x8b0, 1)], ..Default::default() },
        )
    }
    /// The server whose tooltip was drawn since this was asked last.
    pub fn pointed(&self) -> Option<u64> {
        let (at, mut id) = (self.base + CODE + 0xff0, 0u64);
        unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(self.process, at as _, &mut id as *mut _ as _, 8, std::ptr::null_mut());
        }
        if id != 0 {
            self.write(at, &[0; 8])
        }
        (id != 0).then_some(id)
    }
    /// The channel whose header was made last, or 1 for the list of friends.
    pub fn open(&self) -> Option<u64> {
        let mut id = 0u64;
        unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
                self.process,
                (self.base + CODE + 0x900) as _,
                &mut id as *mut _ as _,
                8,
                std::ptr::null_mut(),
            );
        }
        (id != 0).then_some(id)
    }
    /// Whether that's in the favorites.
    pub fn favorites(&self) -> bool {
        let mut is = 0u8;
        unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
                self.process,
                (self.base + CODE + 0x8a8) as _,
                &mut is as *mut _ as _,
                1,
                std::ptr::null_mut(),
            );
        }
        is == 1
    }
    /// Notes which plugins want icons; whether that changed.
    pub fn show(&mut self, plugins: &[bool]) -> bool {
        let new = self.plugins != plugins;
        if new {
            self.plugins = plugins.into()
        }
        new
    }
    /// CallTimer: since when you're in a voice channel, if that's to be shown. Whether there's a place for it.
    pub fn joined(&self, since: Option<u64>) {
        if self.panel {
            self.write(self.base + CODE + 0xdc8, &since.unwrap_or(0).to_le_bytes())
        }
    }
    /// UserVoiceShow: the voice channel, or call in a direct message, that's joined instead of opened when Discord is told to go there. Whether it can be.
    pub fn join(&self, channel: u64, call: bool) -> bool {
        let can = if call { self.calls } else { self.joins };
        if can {
            self.write(self.base + CODE + 0xfe0, &(channel | (call as u64) << 63).to_le_bytes())
        }
        can
    }
    /// Whose profile is opened when Discord is told to go anywhere. Whether it can be.
    pub fn profile(&self, user: u64) -> bool {
        if self.profiles {
            self.write(self.base + CODE + 0x890, &[0; 4]);
            self.write(self.base + CODE + 0xff8, &user.to_le_bytes())
        }
        self.profiles
    }
    /// The same for the small one, to the right of something: where that is in Discord's window (x, y, width, height).
    pub fn popout(&self, user: u64, guild: u64, by: [f32; 4]) -> bool {
        if self.popouts {
            self.write(
                self.base + CODE + 0x888,
                &guild.to_le_bytes().into_iter().chain(1u32.to_le_bytes()).chain(by.into_iter().flat_map(f32::to_le_bytes)).collect::<Vec<_>>(),
            );
            self.write(self.base + CODE + 0xff8, &user.to_le_bytes());
        }
        self.popouts
    }
    /// The same for the messages with somebody, whether there are any yet or not.
    pub fn message(&self, user: u64) -> bool {
        if self.messages {
            self.write(self.base + CODE + 0x890, &2u32.to_le_bytes());
            self.write(self.base + CODE + 0xff8, &user.to_le_bytes())
        }
        self.messages
    }
    pub fn messages(&self) -> bool {
        self.messages
    }
    /// None of them any more, if Discord never went there.
    pub fn stay(&self, id: u64) {
        for (on, o) in [(self.joins, 0xfe0), (self.profiles || self.messages, 0xff8)] {
            let (at, mut now) = (self.base + CODE + o, 0u64);
            unsafe {
                windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(self.process, at as _, &mut now as *mut _ as _, 8, std::ptr::null_mut());
            }
            if on && now & !(1 << 63) == id {
                self.write(at, &[0; 8])
            }
        }
    }
    /// WhoReacted: what makes the avatars in reactions open profiles, or 0.
    pub fn reactors(&self) -> u64 {
        if self.covers && self.profiles {
            (self.base + addr(&raw const cute_cave_reactors) - addr(&raw const cute_cave)) as u64
        } else {
            0
        }
    }
    /// ViewIcons: whether pictures on profiles can be clicked.
    pub fn clickable(&self, on: bool) {
        self.write(self.base + CODE + 0xdc0, &[on as u8])
    }
    /// Whether times have letters.
    pub fn letters(&self, on: bool) {
        self.write(self.base + CODE + 0xaf8, &[on as u8])
    }
    /// The icons of somebody or a channel; those of the voice channel somebody is in say what's about that. And when they came there, or 0.
    pub fn set(&mut self, id: u64, icons: &[Icon], about: Option<u64>, since: u32) {
        self.put(id, icons, about, since, 0)
    }
    /// The same with a number that's another one when what it says is.
    fn put(&mut self, id: u64, icons: &[Icon], about: Option<u64>, since: u32, new: u32) {
        if id == 0 || icons.is_empty() && since == 0 && !self.rows.contains_key(&id) {
            return;
        }
        let Some(r) = self.row(id) else { return };
        let mut b = [0u8; ROW];
        for (i, (n, x)) in icons.iter().filter_map(|x| Some((*self.numbers.get(x.name)?, x))).take(13).enumerate() {
            b[8 + i * 8..][..8].copy_from_slice(&(n as u64 | (x.places as u64) << 16 | (x.size as u64) << 24 | (look(x) as u64) << 32).to_le_bytes());
        }
        let text = about.and_then(|c| self.texts.all.get(&c)).map_or(0, |x| x.0 as u32);
        b[ROW - 16..ROW - 12].copy_from_slice(&new.to_le_bytes());
        b[ROW - 8..ROW - 4].copy_from_slice(&since.to_le_bytes());
        b[ROW - 4..].copy_from_slice(&text.to_le_bytes());
        b[..8].copy_from_slice(&id.to_le_bytes());
        self.write(self.at + r * ROW, &b);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    // `cave_test_call` calls a function with eight arguments and tells whether it kept what it has to keep.
    // The others stand in for Discord's: they note who was called with what, check the stack, and leave rubbish in
    // everything a function may change. `cave_test_row` makes a line on the way, like Discord's rows.
    core::arch::global_asm!(
        r#"
    cave_test_call:
        .irp r, rbx, rbp, rsi, rdi, r12, r13, r14, r15
        push \r
        .endr
        sub rsp, 0x78
        movups [rsp + 0x50], xmm6
        mov [rsp + 0x60], r8
        mov r11, rcx
        mov r10, rdx
        .irp i, 0x20, 0x28, 0x30, 0x38
        mov rax, [r10 + \i]
        mov [rsp + \i], rax
        .endr
        mov rcx, [r10]
        mov rdx, [r10 + 8]
        mov r8, [r10 + 16]
        mov r9, [r10 + 24]
        .irp r, rbx, rbp, rsi, rdi, r12, r13, r14, r15
        mov \r, 0x1234567
        .endr
        pcmpeqd xmm6, xmm6
        call r11
        mov r10, [rsp + 0x60]
        mov [r10], rax
        xor eax, eax
        .irp r, rbx, rbp, rsi, rdi, r12, r13, r14, r15
        cmp \r, 0x1234567
        jne 9f
        .endr
        movmskps ecx, xmm6
        cmp ecx, 15
        sete al
    9:  movups xmm6, [rsp + 0x50]
        add rsp, 0x78
        .irp r, r15, r14, r13, r12, rdi, rsi, rbp, rbx
        pop \r
        .endr
        ret
    cave_test_note:
        // Eight values each: who, four arguments, xmm2 and xmm3, the fifth argument.
        mov r10, [rip + cave_test_log]
        mov [r10], rax
        mov [r10 + 8], rcx
        mov [r10 + 16], rdx
        mov [r10 + 24], r8
        mov [r10 + 32], r9
        movd [r10 + 40], xmm2
        movd [r10 + 44], xmm3
        mov r11, [rsp + 0x30]
        mov [r10 + 48], r11
        lea r11, [r10 + 64]
        mov [rip + cave_test_log], r11
        ret
    .irp n, 1, 2, 3, 4, 5, 6, 7, 8, 9
    cave_test_\n:
        mov eax, \n
        jmp cave_test_any
    .endr
    cave_test_any:
        test spl, 15
        jz 9f
        call cave_test_note
        mov r10, -1
        .irp i, 0x08, 0x10, 0x18, 0x20
        mov [rsp + \i], r10
        .endr
        .irp r, rcx, rdx, r8, r9, r11
        mov \r, r10
        .endr
        .irp r, xmm0, xmm1, xmm2, xmm3, xmm4, xmm5
        pcmpeqd \r, \r
        .endr
        shl eax, 12
        ret
    9:  ud2
    cave_test_room:
        mov eax, 10
        sub rsp, 0x28
        call cave_test_any
        add rsp, 0x28
        lea rax, [rip + cave_test_bytes]
        ret
    cave_test_seconds:
        // The window and the app are kept.
        movups xmm0, [rsp + 0x28]
        movups [rip + cave_test_kept], xmm0
        mov eax, 5
        sub rsp, 0x28
        call cave_test_any
        add rsp, 0x28
        mov eax, 1
        mov edx, 65
        ret
    // Memory that's new each time.
    cave_test_more:
        push rcx
        mov eax, 10
        sub rsp, 0x20
        call cave_test_any
        add rsp, 0x20
        pop rcx
        add rcx, 15
        and rcx, -16
        mov r8, [rip + cave_test_used]
        lea rax, [rip + cave_test_heap]
        add rax, r8
        add r8, rcx
        mov [rip + cave_test_used], r8
        ret
    // A picture: two numbers, and between them where the address is and how long.
    cave_test_picture:
        push rcx
        mov r10, [rdx + 8]
        mov [rcx + 8], r10
        mov r10, [rdx + 16]
        mov [rcx + 16], r10
        mov qword ptr [rcx], 0x77
        mov qword ptr [rcx + 24], 0x88
        mov eax, 11
        sub rsp, 0x20
        call cave_test_any
        add rsp, 0x20
        pop rax
        ret
    // Keeps the arguments from the fifth on, and the 14h bytes the seventh points to.
    cave_test_popout:
        .irp i, 0, 8, 16, 24, 32, 40, 48
        mov rax, [rsp + 0x28 + \i]
        mov [rip + cave_test_kept + \i], rax
        .endr
        mov r11, [rsp + 0x38]
        movups xmm0, [r11]
        movups [rip + cave_test_kept + 64], xmm0
        mov eax, [r11 + 16]
        mov [rip + cave_test_kept + 80], rax
        mov eax, 13
        jmp cave_test_any
    // Keeps the 98h bytes at rdx.
    cave_test_stack:
        push rcx
        lea r11, [rip + cave_test_kept]
        xor r10d, r10d
    1:  mov rax, [rdx + r10]
        mov [r11 + r10], rax
        add r10d, 8
        cmp r10d, 0x98
        jne 1b
        mov eax, 12
        sub rsp, 0x20
        call cave_test_any
        add rsp, 0x20
        pop rax
        ret
    cave_test_row:
        test spl, 15
        jz 9b
        mov eax, 100
        call cave_test_note
        sub rsp, 0x28
        mov rcx, 0x55
        mov rdx, 0x66
        call [rip + cave_test_line]
        add rsp, 0x28
        mov eax, 100
        jmp cave_test_any
    .bss
    .p2align 3
    cave_test_log: .quad 0
    cave_test_line: .quad 0
    cave_test_bytes: .skip 0x100
    cave_test_used: .quad 0
    cave_test_kept: .skip 0x98
    .p2align 4
    cave_test_heap: .skip 0x4000
    .text
    "#
    );
    extern "C" {
        fn cave_test_call(f: usize, args: *const u64, out: *mut u64) -> u32;
        fn cave_test_row();
        fn cave_test_1();
        fn cave_test_2();
        fn cave_test_3();
        fn cave_test_4();
        fn cave_test_5();
        fn cave_test_6();
        fn cave_test_7();
        fn cave_test_8();
        fn cave_test_9();
        fn cave_test_room();
        fn cave_test_seconds();
        fn cave_test_more();
        fn cave_test_picture();
        fn cave_test_stack();
        fn cave_test_popout();
        static mut cave_test_bytes: [u64; 32];
        static mut cave_test_kept: [u64; 19];
        static mut cave_test_log: *mut u64;
        static mut cave_test_line: usize;
    }
    /// Our code in this process, with stand-ins for Discord's functions.
    struct Here {
        at: usize,
        entries: Vec<usize>,
        log: Vec<u64>,
    }
    /// What the stand-ins store is kept in one place.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    impl Here {
        fn new(functions: &[(usize, unsafe extern "C" fn())], values: &[(usize, u64)], calls: &[(With, unsafe extern "C" fn(), u8)]) -> Self {
            use windows_sys::Win32::System::{Memory::*, Threading::GetCurrentProcess};
            unsafe {
                let at = crate::launch::near(GetCurrentProcess(), code().as_ptr() as usize & !0xffff, LEN + 0x1000).unwrap() as usize;
                let c = Cave {
                    functions: functions.iter().map(|f| (f.0, f.1 as usize)).collect(),
                    values: values.into(),
                    calls: calls
                        .iter()
                        .enumerate()
                        .map(|(i, c)| Call { at: at + LEN + i * 5, old: vec![0; 5], to: c.1 as usize, with: c.0, place: c.2 })
                        .collect(),
                    ..Default::default()
                };
                let (b, p) = c.place(0, at).unwrap();
                std::ptr::copy_nonoverlapping(b.as_ptr(), at as *mut u8, b.len());
                assert!(VirtualProtect(at as _, CODE, PAGE_EXECUTE_READ, &mut 0) != 0);
                Self {
                    at,
                    entries: p.iter().map(|p| (p.rva + 5).wrapping_add_signed(i32::from_le_bytes(p.new[1..5].try_into().unwrap()) as isize)).collect(),
                    log: vec![0; 256 * 8],
                }
            }
        }
        fn put(&self, o: usize, v: &[u64]) {
            unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), (self.at + CODE + o) as *mut u64, v.len()) }
        }
        fn read(&self, o: usize) -> u64 {
            unsafe { *((self.at + CODE + o) as *const u64) }
        }
        /// The icons of an id, as cutecord writes them.
        fn icons(&self, id: u64, icons: &[(u16, u8, u8, u32)]) {
            let v: Vec<u64> =
                std::iter::once(id).chain(icons.iter().map(|i| i.0 as u64 | (i.1 as u64) << 16 | (i.2 as u64) << 24 | (i.3 as u64) << 32)).chain([0]).collect();
            self.put(TABLE - CODE + (id.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50) as usize * ROW, &v);
        }
        /// `run` can't set rbx and rbp: another entry that does, to the same, around one of ours.
        fn with_rbx(&mut self, entry: usize, v: u64) {
            let mut b = vec![0x53, 0x55, 0x48, 0xbb];
            b.extend(v.to_le_bytes()); // push rbx; push rbp; mov rbx, v
            b.extend([0x48, 0x89, 0xdd, 0x48, 0x83, 0xec, 0x28, 0x48, 0xb8]);
            b.extend((entry as u64).to_le_bytes()); // mov rbp, rbx; sub rsp, 40; mov rax, entry
            b.extend([0xff, 0xd0, 0x48, 0x83, 0xc4, 0x28, 0x5d, 0x5b, 0xc3]); // call rax; add rsp, 40; pop rbp; pop rbx; ret
            use windows_sys::Win32::System::Memory::*;
            unsafe {
                let m = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
                std::ptr::copy_nonoverlapping(b.as_ptr(), m, b.len());
                self.entries.push(m as usize)
            }
        }
        /// The same for rsi.
        fn with_rsi(&mut self, entry: usize, v: u64) {
            let n = self.entries.len();
            self.with_rbx(entry, v);
            // push rsi; push rbp; mov rsi, v; mov rbp, rsi; ..; pop rbp; pop rsi; ret
            unsafe {
                let m = self.entries[n] as *mut u8;
                for (o, x) in [(0, 0x56), (3, 0xbe), (14, 0xf5), (36, 0x5e)] {
                    *m.add(o) = x
                }
            }
        }
        /// The same for rdi.
        fn with_rdi(&mut self, entry: usize, v: u64) {
            let n = self.entries.len();
            self.with_rbx(entry, v);
            // push rdi; push rbp; mov rdi, v; mov rbp, rdi; ..; pop rbp; pop rdi; ret
            unsafe {
                let m = self.entries[n] as *mut u8;
                for (o, x) in [(0, 0x57), (3, 0xbf), (14, 0xfd), (36, 0x5f)] {
                    *m.add(o) = x
                }
            }
        }
        /// Runs one entry; what it returned, and what was called.
        fn run(&mut self, entry: usize, args: [u64; 8]) -> (u64, Vec<[u64; 8]>) {
            self.log.fill(0);
            let mut out = 0;
            unsafe {
                cave_test_log = self.log.as_mut_ptr();
                assert_eq!(cave_test_call(self.entries[entry], args.as_ptr(), &mut out), 1, "registers changed");
            }
            (out, self.log.chunks(8).take_while(|c| c[0] != 0).map(|c| c.try_into().unwrap()).collect())
        }
    }
    const DOT: u64 = 6f32.to_bits() as u64 | (1f32.to_bits() as u64) << 32;

    #[test]
    fn text_rows_get_dots_and_icons() {
        let _one = ONE.lock().unwrap();
        let (id, other) = (600_000_000_000_000_002, 77);
        let mut channel = [0u64; 0x24];
        channel[0xd8 / 8] = id;
        let mut h = Here::new(
            &[(0, cave_test_3), (SPACING, cave_test_4), (DOTS, cave_test_5), (0x918, cave_test_6)],
            &[(0xd8, 0xd8), (0xe0, 0xfe), (0xe8, 0x104), (0x1100, 0x100)],
            &[(With::TextRow, cave_test_row, 0), (With::TextLine, cave_test_2, 0)],
        );
        unsafe { cave_test_line = h.entries[1] }
        let a = [channel.as_ptr() as u64, 2, 3, 4, 5, 6, 7, 8];
        let who = |l: &[[u64; 8]]| l.iter().map(|c| c[0]).collect::<Vec<_>>();
        // Nothing for this channel: only Discord's functions, with what they were called with.
        h.put(0x100, &[1, other]);
        let (_, l) = h.run(0, a);
        assert_eq!(who(&l), [100, 2, 100]);
        assert!(l[0][1..5] == a[..4] && l[0][6] == 5 && l[1][1..3] == [0x55, 0x66]);
        // Somebody is typing: the dots are made with the channel as their key and added to the finished line.
        h.put(0x100, &[2, other, id]);
        h.put(0xb00, &[0x1007_1008]);
        let (_, l) = h.run(0, a);
        assert_eq!(who(&l), [100, 2, 5, 6, 100]);
        assert!(l[2][1..3] == [id, 0xa6a6_a6ff] && l[2][5] == DOT && l[3][1..3] == [2 << 12, 5 << 12]);
        assert_eq!((h.read(0x920), h.read(0xd0)), (0, 0));
        // With an icon at the end, and a look and an icon of the channel's own.
        h.icons(id, &[(290, END | MUTED, 20, 0), (391, CHANNEL, 20, 0)]);
        let (_, l) = h.run(0, a);
        assert_eq!(who(&l), [100, 2, 4, 3, 5, 6, 100]);
        assert!(l[3][1] == (2 << 12) + 0x10 && channel_look(&channel) == (391, 1));
        // The buttons of a hidden one go away, those of others don't.
        for (page, left) in [(0, 0x0101), (CLOSED, 0), (BARE, 0)] {
            channel[0x100 / 8] = 0x0101;
            h.icons(id, &[(391, CHANNEL, 20, 0), (391, 0, 0, page)]);
            h.run(0, a);
            assert_eq!(unsafe { (&raw const channel[0x100 / 8]).read_volatile() } & 0xffff, left);
        }
        h.icons(id, &[(290, END | MUTED, 20, 0), (391, CHANNEL, 20, 0)]);
        // Dots that weren't found aren't called.
        h.put(DOTS, &[0]);
        assert_eq!(who(&h.run(0, a).1), [100, 2, 4, 3, 100]);
    }
    /// Runs code that has things in registers which our code reads: rbx and rbp are the first argument, r12 the second,
    /// rdx the third. Returns rdx, and checks that nothing else changed.
    fn with_registers(entry: usize, rbp: *const u64, r12: *const u64, rdx: u64) -> u64 {
        let (out, same): (u64, u64);
        unsafe {
            std::arch::asm!("push rbp", "push r12", "push rbx", "mov rbp, rsi", "mov rbx, rsp", "and rsp, -16", "mov r12, rdi",
            "mov rcx, 1", "mov r8, 2", "mov r9, 3", "mov r10, 4", "mov r11, 5", "mov rsi, 6", "mov rdi, 7", "call rax",
            "sub rcx, 1", "sub r8, 2", "sub r9, 3", "sub r10, 4", "sub r11, 5", "sub rsi, 6", "sub rdi, 7",
            "or rcx, r8", "or rcx, r9", "or rcx, r10", "or rcx, r11", "or rcx, rsi", "or rcx, rdi",
            "mov rsp, rbx", "pop rbx", "pop r12", "pop rbp",
            inout("rax") entry => _, inout("rsi") rbp => _, inout("rdi") r12 => _, inout("rdx") rdx => out, out("rcx") same, out("r8") _, out("r9") _, out("r10") _, out("r11") _)
        }
        assert_eq!(same, 0, "registers changed");
        out
    }

    #[test]
    fn messages_get_icons_after_the_name() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_003;
        // A message whose author is at 0x40 (their id at 8), and what the line is made from, with the message at 0x18.
        let author = [0u64, id];
        let mut message = [0u64; 16];
        message[8] = author.as_ptr() as u64;
        let line = [0, 0, 0, message.as_ptr() as u64, 0];
        let mut h = Here::new(
            &[
                (0x48, cave_test_1),
                (0x50, cave_test_2),
                (0x58, cave_test_3),
                (0x60, cave_test_4),
                (0x68, cave_test_5),
                (0x70, cave_test_6),
                (0x78, cave_test_7),
                (0xf0, cave_test_8),
            ],
            &[(0x930, 0x18), (0x938, 0x40), (0x940, 8), (0x948, 0x20), (0x950, 0x40)],
            &[(With::Reason, cave_test_9, 0), (With::Message, cave_test_9, 0)],
        );
        let reason = |h: &Here, own: u64, before: u64| {
            let mut frame = line;
            frame[4] = own;
            with_registers(h.entries[0], frame.as_ptr(), message.as_ptr(), before)
        };
        let entry = h.entries[1];
        h.with_rbx(entry, line.as_ptr() as u64);
        let a = [0x1111, 0x2222, 0x3333, 0, 0, 0, 0, 0];
        // Nobody we know, or somebody with icons only elsewhere: as without us.
        for icons in [None, Some(MEMBERS | END)] {
            if let Some(p) = icons {
                h.icons(id, &[(290, p, 20, 0)])
            }
            assert_eq!((reason(&h, 0, 0x500), reason(&h, 1, 0x500), reason(&h, 0, 0x501)), (0x500, 0x501, 0x501));
            let (r, l) = h.run(2, a);
            assert!(r == 9 << 12 && l.len() == 1 && l[0][..4] == [9, 0x1111, 0x2222, 0x3333]);
        }
        // Two icons for here, one for elsewhere.
        h.icons(id, &[(290, MEMBERS, 17, 0), (291, MESSAGES, 20, 0x45a366ff), (292, MESSAGES | MEMBERS, 20, 0)]);
        assert_eq!((reason(&h, 0, 0x500), reason(&h, 1, 0x500)), (0x501, 0x501));
        let (r, l) = h.run(2, a);
        assert_eq!(l.iter().map(|c| c[0]).collect::<Vec<_>>(), [9, 1, 2, 3, 4, 5, 1, 7, 6, 1, 7, 6, 4, 8, 6, 4, 8, 6, 7, 6]);
        // Discord's own first, and all of ours goes into what that returned.
        assert!(r == 0x1111 && l[0][..4] == [9, 0x1111, 0x2222, 0x3333] && l[19][1] == 0x1111 && l[4][1] as u8 == 2 && l[12][1] as u8 == 20);
        let ours = l[8][1];
        assert!(l[5][1] == ours && [11, 14, 17].iter().all(|i| l[*i][1] == ours) && l[18][2] == ours && l[19][2] == l[18][1]);
    }

    #[test]
    fn direct_messages_get_icons_after_the_name() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_005;
        let mut from = [1u64, id];
        let frame = [0, 0, from.as_ptr() as u64];
        let mut h = Here::new(
            &[
                (0x48, cave_test_1),
                (0x50, cave_test_2),
                (0x58, cave_test_3),
                (0x60, cave_test_4),
                (0x68, cave_test_5),
                (0x70, cave_test_6),
                (0x78, cave_test_7),
                (0xf0, cave_test_8),
            ],
            &[(0x958, 0x10)],
            &[(With::Dm, cave_test_9, 0)],
        );
        let entry = h.entries[0];
        h.with_rbx(entry, frame.as_ptr() as u64);
        let a = [0x1111, 0x2222, 0x3333, 0, 0, 0, 0, 0];
        let alone = |h: &mut Here| {
            let (r, l) = h.run(1, a);
            r == 9 << 12 && l.len() == 1 && l[0][..4] == [9, 0x1111, 0x2222, 0x3333]
        };
        assert!(alone(&mut h));
        h.icons(id, &[(290, MESSAGES, 20, 0)]);
        assert!(alone(&mut h));
        h.icons(id, &[(290, MESSAGES, 20, 0), (291, DMS | MEMBERS, 17, 0)]);
        let (r, l) = h.run(1, a);
        assert!(r == 0x1111 && l[0][..4] == [9, 0x1111, 0x2222, 0x3333] && l.last().unwrap()[1] == 0x1111);
        assert_eq!(l.iter().map(|c| c[0]).collect::<Vec<_>>(), [9, 1, 2, 3, 4, 5, 1, 7, 6, 1, 7, 6, 4, 8, 6, 7, 6]);
        // A group has nobody there, whatever is left in that place.
        unsafe { std::ptr::write_volatile(&mut from[0], 0) }
        assert!(alone(&mut h));
    }

    #[test]
    fn profiles_get_icons_after_the_name() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_006;
        let from = [0u64, id];
        let mut h = Here::new(
            &[
                (0, cave_test_1),
                (SPACING, cave_test_2),
                (0x960, cave_test_3),
                (0x968, cave_test_4),
                (0x970, cave_test_5),
                (0x978, cave_test_6),
                (0x980, cave_test_7),
            ],
            &[(0x988, 8)],
            &[(With::Profile, cave_test_9, 0)],
        );
        let entry = h.entries[0];
        h.with_rsi(entry, from.as_ptr() as u64);
        let a = [0x1111, 0x2222, 0, 0, 0, 0, 0, 0];
        for icons in [None, Some(DMS | MEMBERS)] {
            if let Some(p) = icons {
                h.icons(id, &[(290, p, 20, 0)])
            }
            let (r, l) = h.run(1, a);
            assert!(r == 9 << 12 && l.len() == 1 && l[0][..3] == [9, 0x1111, 0x2222]);
        }
        h.icons(id, &[(290, MESSAGES, 20, 0), (291, PROFILE, 16, 0)]);
        let (r, l) = h.run(1, a);
        assert_eq!(l.iter().map(|c| c[0]).collect::<Vec<_>>(), [2, 3, 4, 5, 6, 7, 9, 2, 1, 9]);
        // Each gets what the one before returned; the name goes into our line, and that where the name would have been.
        assert!(
            (2..6).all(|i| l[i][1] == l[i - 1][0] << 12)
                && l[6][1..3] == [7 << 12, 0x2222]
                && l[8][1] == (9 << 12) + 0x10
                && l[9][1..3] == [0x1111, 9 << 12]
                && r == 9 << 12
        );
        assert!(l[0][1] as u8 == 6 && l[7][1] as u8 == 16);
    }

    #[test]
    fn your_popout_and_embeds_of_profiles_get_icons() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_013;
        let from = [0u64, 0, id];
        // 5 makes the line, 7 puts the username's box into it, 3 is what makes that box, 4 what puts a name into its line.
        let mut h = Here::new(
            &[
                (0, cave_test_1),
                (SPACING, cave_test_6),
                (0x918, cave_test_7),
                (0x960, cave_test_6),
                (0x968, cave_test_6),
                (0x970, cave_test_6),
                (0x978, cave_test_6),
                (0x980, cave_test_5),
            ],
            &[(0xd40, 16)],
            &[(With::Account, cave_test_3, 0), (With::Embed, cave_test_4, 0)],
        );
        let entry = h.entries[1];
        h.with_rbx(entry, from.as_ptr() as u64);
        for (places, n) in [(BADGES, 2), (MESSAGES | PROFILE, 0)] {
            for who in [OWN, id] {
                h.icons(who, &[(290, places, 20, 0x45a366ff), (291, places, 17, 0xda3e44ff), (292, MEMBERS, 16, 0)])
            }
            let got = |l: &[[u64; 8]]| l.iter().filter(|c| c[0] == 1).map(|c| c[1]).collect::<Vec<_>>();
            let (r, l) = h.run(0, [0x1111, 0x2222, 0, 0, 0, 0, 0, 0]);
            assert_eq!(l[0][..3], [3, 0x1111, 0x2222]);
            assert_eq!(r, if n > 0 { 7 << 12 } else { 3 << 12 });
            assert_eq!(l.iter().filter(|c| c[0] == 7).map(|c| [c[1], c[2]]).collect::<Vec<_>>(), if n > 0 { vec![[5 << 12, 3 << 12]] } else { vec![] });
            assert_eq!(got(&l), vec![(7 << 12) + 0x10; n]);
            let (r, l) = h.run(2, [0x1111, 0x2222, 0, 0, 0, 0, 0, 0]);
            assert!(r == 4 << 12 && l[0][..3] == [4, 0x1111, 0x2222]);
            assert_eq!(got(&l), vec![(4 << 12) + 0x10; n]);
        }
    }
    #[test]
    fn small_profiles_get_icons() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_014;
        let from = [0u64, 0, id];
        // 5 makes the line, 7 puts the name's box into it, 3 is what makes that box, 4 what puts something into the list.
        let mut h = Here::new(
            &[
                (0, cave_test_1),
                (SPACING, cave_test_6),
                (0x918, cave_test_7),
                (0x960, cave_test_6),
                (0x968, cave_test_6),
                (0x970, cave_test_6),
                (0x978, cave_test_6),
                (0x980, cave_test_5),
            ],
            &[(0xe88, 16)],
            &[(With::SmallName, cave_test_3, 0), (With::SmallBadges, cave_test_4, 0)],
        );
        for i in 0..2 {
            let entry = h.entries[i];
            h.with_rdi(entry, from.as_ptr() as u64)
        }
        for (places, name, badges) in [(MESSAGES, 0, 0), (PROFILE, 2, 0), (BADGES, 0, 2), (PROFILE | BADGES, 2, 2)] {
            h.icons(id, &[(290, places, 20, 0x45a366ff), (291, places, 17, 0xda3e44ff), (292, MEMBERS, 16, 0)]);
            let of = |l: &[[u64; 8]], n: u64| l.iter().filter(|c| c[0] == n).map(|c| [c[1], c[2]]).collect::<Vec<_>>();
            let (r, l) = h.run(2, [0x1111, 0x2222, 0, 0, 0, 0, 0, 0]);
            assert_eq!(l[0][..3], [3, 0x1111, 0x2222]);
            assert_eq!(r, if name > 0 { 7 << 12 } else { 3 << 12 });
            assert_eq!(of(&l, 7), if name > 0 { vec![[5 << 12, 3 << 12]] } else { vec![] });
            assert_eq!(of(&l, 1).iter().map(|c| c[0]).collect::<Vec<_>>(), vec![(7 << 12) + 0x10; name]);
            for had in [0, 0x2222] {
                let (r, l) = h.run(3, [0x1111, had, 0, 0, 0, 0, 0, 0]);
                assert_eq!(r, 4 << 12);
                assert_eq!(of(&l, 4), if badges > 0 { vec![[0x1111, 5 << 12], [0x1111, had]] } else { vec![[0x1111, had]] });
                assert_eq!(of(&l, 1).iter().map(|c| c[0]).collect::<Vec<_>>(), vec![(5 << 12) + 0x10; badges]);
            }
        }
    }
    #[test]
    fn profiles_get_icons_before_the_badges() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_012;
        let from = [0u64, id];
        // 5 makes the box, 2 makes room, 3 is what makes the list, 4 what joins two.
        let mut h = Here::new(
            &[
                (0, cave_test_1),
                (SPACING, cave_test_6),
                (0xf8, cave_test_2),
                (0x960, cave_test_6),
                (0x968, cave_test_6),
                (0x970, cave_test_6),
                (0x978, cave_test_6),
                (0x980, cave_test_5),
            ],
            &[(0x988, 8)],
            &[(With::Tagged, cave_test_3, 0), (With::Badges, cave_test_4, 0)],
        );
        let entry = h.entries[1];
        h.with_rsi(entry, from.as_ptr() as u64);
        for (icons, tag, had, want) in [
            (MESSAGES, 1, vec![7, 8], vec![7, 8]),
            (BADGES, 1, vec![7, 8], vec![7, 5 << 12, 8]),
            (BADGES, 0, vec![8], vec![5 << 12, 8]),
            (BADGES, 1, vec![7], vec![7, 5 << 12]),
            (BADGES, 0, vec![], vec![5 << 12]),
        ] {
            for room in [had.len() as u64, 4] {
                let shown = icons == BADGES;
                h.icons(id, &[(290, icons, 20, 0x45a366ff), (291, PROFILE, 16, 0)]);
                let given = [1u64, tag, 0, 0, 0, 0];
                let (r, l) = h.run(0, [0x1111, given.as_ptr() as u64, 0, 0, 0, 0, 0, 0]);
                assert!(r == 3 << 12 && l.len() == 1 && l[0][1..3] == [0x1111, given.as_ptr() as u64]);
                let mut list = [0u64; 5];
                list[..had.len()].copy_from_slice(&had);
                let start = list.as_mut_ptr() as u64;
                let mut both = [1u64, 1, 2, 9, start, start, room, start + had.len() as u64 * 8];
                let (r, l) = h.run(2, [0x2222, both.as_mut_ptr() as u64, 0, 0, 0, 0, 0, 0]);
                assert!(r == 4 << 12 && l.last().unwrap()[..3] == [4, 0x2222, both.as_ptr() as u64]);
                assert_eq!(l.iter().filter(|c| c[0] == 2).count(), (shown && room == had.len() as u64) as usize);
                assert_eq!(l.iter().filter(|c| c[0] == 1).map(|c| c[1]).collect::<Vec<_>>(), if shown { vec![(5 << 12) + 0x10] } else { vec![] });
                assert_eq!(unsafe { std::slice::from_raw_parts(start as *const u64, want.len()) }, want);
                assert_eq!(both, [1, 1, 2, 9, start, start, room, start + want.len() as u64 * 8]);
            }
        }
    }

    #[test]
    fn icons_say_what_they_are() {
        let _one = ONE.lock().unwrap();
        let (id, own) = (600_000_000_000_000_008, |p: *const u8| addr(p) - addr(&raw const cute_cave));
        // 1 makes a box or a style, 2 an id, 3 a text, 4 a tooltip, 5 a click, 6 a child, 7 adds one, 8 an icon, 9 is Discord's or tells a thread, 10 has memory.
        let mut f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0x48, cave_test_1),
            (0x50, cave_test_1),
            (0x60, cave_test_1),
            (0x70, cave_test_7),
            (0xf0, cave_test_8),
            (0x990, cave_test_2),
            (0x9a8, cave_test_3),
            (0x998, cave_test_4),
            (0x9a0, cave_test_5),
            (0x9b0, cave_test_6),
            (0x9b8, cave_test_room),
            (0x9e0, cave_test_room),
            (0x9d8, cave_test_1),
            (0xa70, cave_test_1),
            (0xa68, cave_test_1),
        ];
        f.extend([
            (0x960, cave_test_1 as unsafe extern "C" fn()),
            (0x968, cave_test_1),
            (0x970, cave_test_1),
            (0x978, cave_test_1),
            (0x980, cave_test_1),
            (0, cave_test_7),
            (0x9d0, cave_test_2),
        ]);
        let from = [0u64, id];
        let mut h = Here::new(&f, &[(0x988, 8), (0x9c0, 0x48), (0x9c8, 0x10)], &[(With::Profile, cave_test_9, 0)]);
        let entry = h.entries[0];
        h.with_rsi(entry, from.as_ptr() as u64);
        for p in [&raw const cute_cave_draw, &raw const cute_cave_click, &raw const cute_cave_gone] {
            h.entries.push(h.at + own(p))
        }
        // The texts: "Mobile" for a platform, and what the row says.
        let mut t = Texts::default();
        let mut w = t.start();
        w.extend(t.put_in(77, several(&["In Voice Chat".into(), "and more".into()])));
        let say = |h: &Here, w: Vec<(usize, Vec<u8>)>| {
            for (at, b) in w {
                unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), (h.at + SLOTS + at) as *mut u8, b.len()) }
            }
        };
        say(&h, w);
        let who = |l: &[[u64; 8]]| l.iter().map(|c| c[0]).collect::<Vec<_>>();
        let said = |c: &[u64; 8]| unsafe { String::from_utf8(std::slice::from_raw_parts(c[2] as *const u8, c[3] as usize).into()).unwrap() };
        let room = || unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) };
        for (does, text) in [(3u64, "Mobile"), (HIDDEN as u64, "Hidden Channel"), (VOICE as u64, "In Voice Chat")] {
            h.icons(id, &[(290, PROFILE, 16, 0x1234_5600 | does as u32)]);
            h.put(TABLE - CODE + (id.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50) as usize * ROW + ROW - 8, &[7 << 32]);
            // On a profile: a child that draws itself, with notes that say whose it is and that they aren't to be kept.
            let (_, l) = h.run(1, [0x1111, 0x2222, 0, 0, 0, 0, 0, 0]);
            assert_eq!(who(&l), [1, 1, 1, 1, 1, 1, 9, 1, 10, 2, 7, 9]);
            let notes = room();
            assert!(l[8][1..3] == [0x30, 8] && notes[..2] == [1, 2] && notes[2] >> 32 == 0x1234_5600 | does && notes[3..5] == [id, 7]);
            // Drawn: the icon in a box with an id and a tooltip, which can be clicked if it's a voice channel.
            let notes = notes[2..6].to_vec();
            let mut out = [u64::MAX; 5];
            let (r, l) = h.run(2, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 0, 0, 0, 0, 0, 0]);
            assert_eq!(
                who(&l),
                if does == 3 {
                    vec![1, 8, 1, 1, 7, 2, 3, 4, 1, 6]
                } else if does == 6 {
                    vec![1, 8, 1, 1, 7, 2, 3, 4, 1, 10, 6]
                } else {
                    vec![1, 8, 1, 1, 7, 2, 3, 4, 1, 10, 1, 10, 5, 6]
                }
            );
            assert!(
                r == out.as_ptr() as u64
                    && unsafe { std::ptr::read_volatile(&out[4]) } as u8 == 0
                    && said(&l[6]) == text
                    && l[7][5] >> 32 == 11f32.to_bits() as u64
            );
            if does == 6 {
                assert_eq!(room()[9] as u8, 17)
            }
            if does == 7 {
                assert!(l[11][1..3] == [0x18, 8] && room()[..3] == [1, 1, id] && room()[9] as u8 == 5)
            }
        }
        // Without a text there's no tooltip.
        say(&h, t.put_in(77, vec![]));
        let notes = [290 | 7 << 32, id, 7, 1];
        let mut out = [0u64; 5];
        assert_eq!(who(&h.run(2, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 0, 0, 0, 0, 0, 0]).1), [1, 8, 1, 1, 7, 2, 10, 1, 10, 5, 6]);
        // A click tells the thread that listens, if there's one.
        let post = [cave_test_9 as *const () as u64];
        h.put(0x9e8, &[post.as_ptr() as u64]);
        let click = [&notes[1] as *const _ as u64, 0, 0, 0, 0, 0, 0, 0];
        assert!(h.run(3, click).1.is_empty());
        h.put(0x9f0, &[4321]);
        let (_, l) = h.run(3, click);
        assert!(l.len() == 1 && l[0][1..5] == [4321, CLICK as u64, id, 0]);
        // Notes nobody has anymore can be freed.
        let mut notes = [0u64, 2, 0];
        h.run(4, [&raw mut notes[2] as u64, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(unsafe { std::ptr::read_volatile(&notes[1]) }, 1);
    }

    #[test]
    fn the_tooltip_of_a_voice_channel_shows_who_is_there() {
        let _one = ONE.lock().unwrap();
        // 1 makes a box or a style, 2 an id, 3 a text, 4 a tooltip, 5 a click, 6 a child, 7 adds one, 8 an icon, 10 has memory, 11 a picture, 12 avatars.
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0, cave_test_7),
            (0x48, cave_test_1),
            (0x50, cave_test_1),
            (0x58, cave_test_1),
            (0x60, cave_test_1),
            (0x68, cave_test_1),
            (0x70, cave_test_7),
            (0x78, cave_test_6),
            (0xf0, cave_test_8),
            (0x990, cave_test_2),
            (0x998, cave_test_4),
            (0x9a0, cave_test_5),
            (0x9a8, cave_test_3),
            (0x9b0, cave_test_6),
            (0x9b8, cave_test_room),
            (0x9d8, cave_test_1),
            (0x9e0, cave_test_more),
            (0xa70, cave_test_1),
            (0xaa0, cave_test_3),
            (0xaa8, cave_test_7),
            (0xab0, cave_test_1),
            (0xab8, cave_test_9),
            (0xac0, cave_test_1),
            (0xd00, cave_test_stack),
            (0xd08, cave_test_picture),
        ];
        let mut h = Here::new(&f, &[(0x8c8, 0x18), (0x9c0, 0x48)], &[(With::Inside, cave_test_9, 0)]);
        for p in [&raw const cute_cave_draw, &raw const cute_cave_who] {
            h.entries.push(h.at + addr(p) - addr(&raw const cute_cave))
        }
        let mut t = Table::new(-1isize as _, h.at, &Cave::default());
        t.numbers.insert("VoiceNormal".into(), 290);
        let mut r = Room {
            text: "All of it".into(),
            title: "In Voice Chat".into(),
            name: "Zo\u{eb} (S)".into(),
            channel: String::new(),
            icon: "",
            locked: false,
            avatars: vec!["https://a".into(), "https://bb".into()],
            more: 0,
        };
        let what = |l: &[[u64; 8]]| l.iter().map(|c| c[0]).filter(|c| *c != 1).collect::<Vec<_>>();
        let said = |l: &[[u64; 8]]| {
            l.iter()
                .filter(|c| c[0] == 3)
                .map(|c| unsafe { String::from_utf8(std::slice::from_raw_parts(c[2] as *const u8, c[3] as usize).into()).unwrap() })
                .collect::<Vec<_>>()
        };
        let mut tip = [0u64; 8];
        // Only a text, for a tooltip of anything else.
        let (_, l) = h.run(0, [1, 2, tip.as_mut_ptr() as u64, 4, 0, 0, 0, 0]);
        assert!(what(&l) == [9] && l[0][1..3] == [1, 2] && tip == [0; 8]);
        for more in [0, 3] {
            r.more = more;
            t.room(77, &r);
            let n = t.texts.all[&77].0 as u64;
            // The icon has the whole text, and the tooltip gets more: something with one owner that knows which text it is.
            let (notes, mut out) = ([290 | (VOICE as u64) << 32, 77, n, 1], [u64::MAX; 5]);
            let (_, l) = h.run(1, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 0, 0, 0, 0, 0, 0]);
            assert!(said(&l) == ["All of it"] && h.read(0x8c0) == n);
            tip = [0; 8];
            let (_, l) = h.run(0, [1, 2, tip.as_mut_ptr() as u64, 4, 0, 0, 0, 0]);
            assert!(what(&l) == [10, 9] && l.last().unwrap()[1..5] == [1, 2, tip.as_ptr() as u64, l.last().unwrap()[4]] && h.read(0x8c0) == 0);
            assert!(tip[..3] == [0; 3] && tip[5..] == [0; 3] && tip[4] == (h.at + CODE + 0x8d0) as u64);
            let kept = unsafe { std::slice::from_raw_parts(tip[3] as *const u64, 3) };
            assert_eq!(kept, [1, 1, n]);
            let can = unsafe { std::slice::from_raw_parts(tip[4] as *const u64, 6) };
            assert_eq!(can, [0, 8, 8, h.entries[2] as u64, h.entries[2] as u64, h.entries[2] as u64]);
            // Pointed at: both lines, the icon, the avatars, how many more, and all of it as one child.
            let mut out = [u64::MAX; 5];
            let (to, l) = h.run(2, [out.as_mut_ptr() as u64, &kept[2] as *const _ as u64, 3, 4, 0, 0, 0, 0]);
            let line = [3, 7, 6, 7];
            let avatars = [8, 7, 2, 6, 7, 10, 10, 11, 10, 11, 12, 7, 2, 10, 5, 6, 7];
            assert_eq!(what(&l), [&line[..], &line, &avatars, if more > 0 { &line } else { &[] }, &[6, 7, 6]].concat());
            assert_eq!(said(&l), [&["In Voice Chat", "Zo\u{eb} (S)"][..], if more > 0 { &["+3"] } else { &[] }].concat());
            assert!(to == out.as_ptr() as u64 && l.last().unwrap()[1] == to && out[4] == u64::MAX);
            let kept = unsafe { std::ptr::read_volatile(&raw const cave_test_kept) };
            assert_eq!((kept[0], kept[2]), (2, 2));
        }
        // The channel as a mention, with and without an icon, and with a theme by itself or in what it's shared in.
        let mut f = f;
        f.extend([(0xde0, cave_test_room as unsafe extern "C" fn()), (0xe00, cave_test_4), (0xe08, cave_test_1), (0xe20, cave_test_room)]);
        let mut h = Here::new(
            &f,
            &[
                (0x8c8, 0x18),
                (0x9c0, 0x48),
                (0xcf0, 0x204),
                (0xcf8, 0x200),
                (0xde8, 0x208),
                (0xdf0, 0x20c),
                (0xe10, 0xf8),
                (0xdf8, 0x20),
                (0xe38, 0xd0),
                (0xe40, 0x80),
            ],
            &[(With::Inside, cave_test_9, 0)],
        );
        h.entries.push(h.at + addr(&raw const cute_cave_who) - addr(&raw const cute_cave));
        let mut t = Table::new(-1isize as _, h.at, &Cave { values: vec![(0xcf0, 0x204)], ..Default::default() });
        for (n, i) in [("VoiceNormal", 290), ("Stage", 300)] {
            t.numbers.insert(n.into(), i);
        }
        let colours: Vec<u32> = (0..0x100).collect();
        r.more = 0;
        for (icon, kind, before) in [("Stage", 0, 0), ("Stage", 1, 0x70), ("VoiceNormal", 2, 0x10), ("", 0, 0)] {
            (r.channel, r.icon) = ("Zo\u{eb}".into(), icon);
            t.room(77, &r);
            let n = t.texts.all[&77].0 as u64;
            unsafe {
                cave_test_bytes = [0; 32];
                cave_test_bytes[2] = kind;
                cave_test_bytes[3] = colours.as_ptr() as u64 - before
            }
            let mut out = [u64::MAX; 5];
            let (_, l) = h.run(1, [out.as_mut_ptr() as u64, &n as *const _ as u64, 3, 0xa99, 0, 0, 0, 0]);
            let mention = [3, 7, 6, 7, 6, 7, 6, 7, 6, 7, 2, 10, 10, 4, 4, 6, 7, 6, 7];
            assert_eq!(what(&l)[4..][..if icon.is_empty() { 0 } else { 2 }], [8, 7][..if icon.is_empty() { 0 } else { 2 }]);
            assert_eq!(what(&l)[if icon.is_empty() { 4 } else { 6 }..][..mention.len()], mention);
            assert_eq!(said(&l), ["In Voice Chat", "Zo\u{eb}"]);
            // The app's theme, first the text's colour and then what's behind it, the two of the icon below, and the corners.
            assert!(l.iter().any(|c| c[..2] == [10, 0xa99]));
            assert_eq!(l.iter().filter(|c| c[0] == 4).map(|c| c[2]).collect::<Vec<_>>(), [0x81, 0x80, 0x82, 0x83]);
            let b = unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) };
            assert!(b[4] as u32 == 1 && b[16] == 0 && b[19..25] == [0; 6] && b[26..30] == [0x4040_0000_0000_0000; 4] && b[25] == 0 && b[30] == 0);
        }
        // Everybody left: only the text there was.
        let n = t.texts.all[&77].0 as u64;
        t.room(77, &Room::default());
        let mut out = [u64::MAX; 5];
        let (_, l) = h.run(1, [out.as_mut_ptr() as u64, &n as *const _ as u64, 3, 4, 0, 0, 0, 0]);
        assert!(l.is_empty() && out[0] == 0);
    }

    #[test]
    fn pictures_on_profiles_can_be_clicked() {
        let _one = ONE.lock().unwrap();
        let (id, own) = (600_000_000_000_000_010u64, |p: *const u8| addr(p) - addr(&raw const cute_cave));
        // 1 makes a box or a style, 2 an id, 3 a child that draws itself, 5 a click, 6 a child, 7 adds one, 9 is Discord's or tells a thread, 10 has memory.
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0x48, cave_test_1),
            (0x990, cave_test_2),
            (0x9a0, cave_test_5),
            (0x9b0, cave_test_6),
            (0x9b8, cave_test_room),
            (0x9e0, cave_test_room),
            (0x9d8, cave_test_1),
            (0, cave_test_7),
            (0x9d0, cave_test_3),
        ];
        // What a profile is made from: whose, the kind, a banner, whether there's one for the server, and that one's banner.
        let values = [(0xd78, 0), (0xd80, 8), (0xd88, 16), (0xd90, 24), (0xd98, 32), (0x9c0, 0x48), (0xda0, 0x49), (0xda8, 0x50), (0xdb0, 0x58), (0xdb8, 0x60)];
        let mut h = Here::new(&f, &values, &[(With::Picture, cave_test_9, 1), (With::Picture, cave_test_9, 2)]);
        let who = |l: &[[u64; 8]]| l.iter().map(|c| c[0]).collect::<Vec<_>>();
        let room = || unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) };
        let none = u64::MAX;
        for (on, place, kind, banners, shown) in [
            (1, 1, 1, [0, 2, none], true),
            (1, 1, 2, [0, 2, none], true),
            (1, 1, 0, [0, 2, none], false),
            (1, 1, 3, [0, 2, none], false),
            (0, 1, 1, [0, 2, none], false),
            (1, 2, 0, [7, 2, none], true),
            (1, 2, 1, [0, 1, 7], true),
            (1, 2, 1, [0, 1, none], false),
            (1, 2, 1, [0, 2, 7], false),
            (1, 2, 3, [7, 2, none], false),
            (0, 2, 0, [7, 2, none], false),
        ] {
            h.put(0xdc0, &[on]);
            let from = [id, kind, banners[0], banners[1], banners[2]];
            // push r12; sub rsp, 32; mov r12, from; mov rax, entry; call rax; add rsp, 32; pop r12; ret
            let n = h.entries.len();
            h.with_rbx(h.entries[place as usize - 1], 0);
            let mut b = vec![0x41, 0x54, 0x48, 0x83, 0xec, 0x20, 0x49, 0xbc];
            b.extend((from.as_ptr() as u64).to_le_bytes());
            b.extend([0x48, 0xb8]);
            b.extend((h.entries[place as usize - 1] as u64).to_le_bytes());
            b.extend([0xff, 0xd0, 0x48, 0x83, 0xc4, 0x20, 0x41, 0x5c, 0xc3]);
            unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), h.entries[n] as *mut u8, b.len()) }
            // Discord's own comes first, and what it returns is returned; ours is added to that.
            let (r, l) = h.run(n, [0x1111, 0x2222, 0, 0, 0, 0, 0, 0]);
            assert_eq!((r, &l[0][..3]), (9 << 12, &[9, 0x1111, 0x2222][..]));
            assert_eq!(who(&l), if shown { vec![9, 1, 10, 3, 7] } else { vec![9] }, "{on} {place} {kind} {banners:?}");
            if !shown {
                continue;
            }
            assert!(l[4][1] == (9 << 12) + 0x10);
            let notes = room()[2..6].to_vec();
            assert!(notes[..3] == [0xfffe, id, place | kind << 8] && notes[3] != id);
            // Drawn: a box with an id over all of what it's in, with a hand for the pointer, that can be clicked.
            h.entries.push(h.at + own(&raw const cute_cave_draw));
            let mut out = [u64::MAX; 5];
            let (r, l) = h.run(n + 1, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 0, 0, 0, 0, 0, 0]);
            assert_eq!(who(&l), [1, 2, 10, 1, 10, 5, 6]);
            assert!(r == out.as_ptr() as u64 && l[4][1..3] == [0x20, 8] && room()[..4] == [1, 1, id, place | kind << 8]);
            let style = room();
            assert!(style[9] & 0xffff == 0x105 && style[10..12] == [0, 0] && style[12..14] == [0x3f80_0000_0000_0002; 2]);
            // A click says who, and which.
            let post = [cave_test_9 as *const () as u64];
            h.put(0x9e8, &[post.as_ptr() as u64]);
            h.put(0x9f0, &[4321]);
            h.entries.push(h.at + own(&raw const cute_cave_view));
            let (_, l) = h.run(n + 2, [&notes[1] as *const _ as u64, 0, 0, 0, 0, 0, 0, 0]);
            assert!(l.len() == 1 && l[0][1..5] == [4321, CLICK as u64, id, place | kind << 8]);
        }
    }

    #[test]
    fn avatars_of_who_reacted_can_be_clicked() {
        let _one = ONE.lock().unwrap();
        let own = |p: *const u8| addr(p) - addr(&raw const cute_cave);
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0x48, cave_test_1),
            (0x60, cave_test_1),
            (0x990, cave_test_2),
            (0x9a0, cave_test_5),
            (0x9b0, cave_test_6),
            (0x9b8, cave_test_room),
            (0x9e0, cave_test_room),
            (0x9d8, cave_test_1),
            (0, cave_test_7),
            (0x9d0, cave_test_3),
        ];
        let mut h = Here::new(&f, &[(0x9c0, 0x48), (0xda0, 0x49), (0xda8, 0x50), (0xdb0, 0x58), (0xdb8, 0x60)], &[]);
        h.entries.extend([h.at + own(&raw const cute_cave_reactors), h.at + own(&raw const cute_cave_draw)]);
        for (n, shown) in [(1u64, 1u64), (3, 3), (5, 5), (6, 4)] {
            // A list, with what belongs to each left out, and whose they are.
            let mut list = vec![n, 0, 0];
            list.extend(vec![0; n as usize * 6]);
            list.extend((0..n).map(|i| 700 + i));
            let from = list.as_ptr() as u64;
            let (r, l) = h.run(0, [0x1000, from, 0, 0, 0, 0, 0, 0]);
            assert_eq!((r, l.iter().map(|c| c[0]).collect::<Vec<_>>()), (0x1000, [1, 10, 3, 7].repeat(shown as usize)));
            assert!(l.iter().filter(|c| c[0] == 7).all(|c| c[1] == 0x1010));
            // The last of them: the one that isn't covered by another is as wide as it is.
            let notes = unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) }[2..6].to_vec();
            let (left, wide) = ((shown - 1) * 14, if n > 5 { 14 } else { 20 });
            assert_eq!(notes, [0xfffe | left << 16 | wide << 32, 699 + shown, 5, from + shown - 1]);
            let mut out = [u64::MAX; 5];
            let (_, l) = h.run(1, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 0, 0, 0, 0, 0, 0]);
            assert_eq!(l.iter().map(|c| c[0]).collect::<Vec<_>>(), [1, 2, 10, 1, 1, 1, 10, 5, 6]);
            assert!([l[3][1] as u8, l[4][1] as u8] == [left as u8, wide as u8]);
            let made = unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) };
            assert!(made[..4] == [1, 1, 699 + shown, 5] && made[11] as u32 == 0 && made[12] as u32 == 0 && made[13] == 0x3f80_0000_0000_0002);
        }
    }

    #[test]
    fn pictures_of_direct_messages_can_be_clicked() {
        let _one = ONE.lock().unwrap();
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![(0x9e0, cave_test_room), (0x9d8, cave_test_1), (0, cave_test_7), (0x9d0, cave_test_3)];
        let mut h = Here::new(&f, &[], &[(With::OpenPicture, cave_test_9, 3), (With::OpenPicture, cave_test_9, 4)]);
        for (on, place) in [(1, 3), (1, 4), (0, 3)] {
            h.put(0xdc0, &[on]);
            let (r, l) = h.run(place as usize - 3, [0x1111, 0x2222, 0, 0, 0, 0, 0, 0]);
            assert_eq!((r, &l[0][..3]), (9 << 12, &[9, 0x1111, 0x2222][..]));
            assert_eq!(l.iter().map(|c| c[0]).collect::<Vec<_>>(), if on == 1 { vec![9, 1, 10, 3, 7] } else { vec![9] });
            if on == 0 {
                continue;
            }
            let notes = unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) };
            assert!(l[4][1] == (9 << 12) + 0x10 && notes[2..5] == [0xfffe, 1, place]);
        }
    }

    #[test]
    fn rows_show_who_is_typing() {
        let _one = ONE.lock().unwrap();
        let (id, own) = (600_000_000_000_000_009, |p: *const u8| addr(p) - addr(&raw const cute_cave));
        // 1 makes a box or a style, 2 an avatar, 3 gives its address back, 4 an avatar as a child, 5 dots, 6 text, 7 adds something, 8 an id or a tooltip, 9 a child, 10 has memory.
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0, cave_test_7),
            (0x30, cave_test_5),
            (0x38, cave_test_5),
            (0x48, cave_test_1),
            (0x50, cave_test_1),
            (0x58, cave_test_1),
            (0x60, cave_test_1),
            (0x68, cave_test_1),
            (0x70, cave_test_7),
            (0x78, cave_test_1),
            (0x990, cave_test_8),
            (0x998, cave_test_8),
            (0x9a8, cave_test_6),
            (0x9b0, cave_test_9),
            (0x9d0, cave_test_9),
            (0x9d8, cave_test_1),
            (0x9e0, cave_test_room),
            (0xa70, cave_test_1),
            (0xa80, cave_test_2),
            (0xa90, cave_test_4),
            (0xa98, cave_test_3),
            (0xaa0, cave_test_6),
            (0xaa8, cave_test_7),
            (0xab0, cave_test_1),
            (0xab8, cave_test_1),
            (DOTS, cave_test_5),
            (0x918, cave_test_7),
        ];
        let mut h =
            Here::new(&f, &[(0xd8, 0xd8), (0x40, 0x10), (0x9c8, 0x10), (0xa88, 0x17b)], &[(With::TextRow, cave_test_row, 0), (With::TextLine, cave_test_2, 0)]);
        unsafe { cave_test_line = h.entries[1] }
        h.entries.push(h.at + own(&raw const cute_cave_draw));
        let mut channel = [0u64; 0x24];
        channel[0xd8 / 8] = id;
        let who = |l: &[[u64; 8]]| l.iter().map(|c| c[0]).filter(|c| *c != 1).collect::<Vec<_>>();
        let said = |c: &[u64; 8]| unsafe { String::from_utf8(std::slice::from_raw_parts(c[2] as *const u8, c[3] as usize).into()).unwrap() };
        let mut t = Texts::default();
        let mut typing = Typing {
            channel: id,
            text: "Zo\u{eb} and B are typing...".into(),
            avatars: vec!["https://a".into(), "https://bb".into()],
            more: 0,
            show: TYPING_DOTS | TYPING_AVATARS,
        };
        for (more, show, calls) in [
            (0, TYPING_DOTS | TYPING_AVATARS, vec![10, 2, 3, 4, 7, 10, 2, 3, 4, 7, 7, 5, 5, 7, 8, 6, 8, 9]),
            (3, TYPING_AVATARS, vec![10, 2, 3, 4, 7, 10, 2, 3, 4, 7, 7, 6, 7, 7, 8, 6, 8, 9]),
            (3, TYPING_DOTS, vec![5, 5, 7, 8, 6, 8, 9]),
        ] {
            (typing.more, typing.show) = (more, show);
            let mut w = t.start();
            w.extend(t.put_in(id | 1 << 63, people(&typing)));
            for (at, b) in w {
                unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), (h.at + SLOTS + at) as *mut u8, b.len()) }
            }
            let what = t.all[&(id | 1 << 63)].0 as u64 | show as u64;
            h.put(0x100, &[2, 77, id]);
            h.put(0xb00, &[what << 16 | 0x1000]);
            // The row of a text channel gets a child that draws itself, at its end.
            let (_, l) = h.run(0, [channel.as_ptr() as u64, 2, 3, 4, 5, 6, 7, 8]);
            assert_eq!(who(&l), [100, 2, 10, 9, 7, 100]);
            assert!(l[5][1] == (2 << 12) + 0x10 && (h.read(0x920), h.read(0xd0)) == (0, 0));
            let notes = unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) };
            assert_eq!(notes[..6], [1, 2, 0, id, what, id]);
            // Drawn: who it is, and the whole text when it's pointed at.
            let (notes, mut out) = (notes[2..6].to_vec(), [u64::MAX; 5]);
            let (_, l) = h.run(2, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 0, 0, 0, 0, 0, 0]);
            assert_eq!(who(&l), calls);
            let texts: Vec<String> = l.iter().filter(|c| c[0] == 6).map(said).collect();
            assert!(
                texts.last() == Some(&typing.text)
                    && texts.contains(&"+3".to_string()) == (more > 0 && show & TYPING_AVATARS != 0)
                    && unsafe { std::ptr::read_volatile(&out[4]) } as u8 == 0
            );
            if show & TYPING_AVATARS != 0 {
                // The last address, which nobody kept: how many have it, and the text.
                let b = unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) };
                assert!(
                    b[..2] == [0, 1]
                        && b[2].to_le_bytes() == *b"https://"
                        && b[3].to_le_bytes()[..2] == *b"bb"
                        && l.iter().find(|c| c[0] == 10).unwrap()[1..3] == [32, 8]
                );
            }
        }
        // With what Discord has for avatars that overlap: a list of them for it, in a box that takes the click.
        h.put(0xd00, &[cave_test_stack as *const () as u64, cave_test_picture as *const () as u64]);
        h.put(0x9a0, &[cave_test_5 as *const () as u64]);
        h.put(0x9e0, &[cave_test_more as *const () as u64]);
        (typing.more, typing.show) = (3, TYPING_AVATARS);
        let mut w = t.start();
        w.extend(t.put_in(id | 1 << 63, people(&typing)));
        for (at, b) in w {
            unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), (h.at + SLOTS + at) as *mut u8, b.len()) }
        }
        let what = t.all[&(id | 1 << 63)].0 as u64 | TYPING_AVATARS as u64;
        let (notes, mut out) = ([0, id, what, id], [u64::MAX; 5]);
        let (_, l) = h.run(2, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 0, 0, 0, 0, 0, 0]);
        assert_eq!(who(&l), [10, 10, 11, 10, 11, 12, 7, 8, 10, 5, 9, 7, 6, 7, 7, 8, 6, 8, 9]);
        let kept = unsafe { std::ptr::read_volatile(&raw const cave_test_kept) };
        let bytes: Vec<u8> = kept.iter().flat_map(|x| x.to_le_bytes()).collect();
        assert!(
            kept[0] == 2
                && kept[2] == 2
                && kept[3] == 0
                && bytes[0x20..0x24] == [255; 4]
                && bytes[0x28] == 5
                && kept[6] == id
                && bytes[0x38] == 0x18
                && bytes[0x50] == 0xff
                && kept[13] == 2
                && kept[14] == 0
                && kept[16] == 0
                && kept[18] == 0
        );
        for (i, want) in typing.avatars.iter().enumerate() {
            let x = unsafe { std::slice::from_raw_parts((kept[1] as usize + i * 0x38) as *const u64, 7) };
            // The picture as Discord made it, and the address, which this one keeps.
            assert!((x[0], x[3], x[4] as u8, x[1], x[2]) == (0x77, 0x88, 0x19, x[5], x[6]) && x[6] == want.len() as u64);
            let text = unsafe { std::slice::from_raw_parts(x[5] as *const u8, 16 + want.len()) };
            assert!(text[..16] == [[1u8, 0, 0, 0, 0, 0, 0, 0]; 2].concat() && &text[16..] == want.as_bytes());
        }
        // Without what's needed for that, they're Discord's dots.
        h.put(0xa80, &[0]);
        assert_eq!(who(&h.run(0, [channel.as_ptr() as u64, 2, 3, 4, 5, 6, 7, 8]).1), [100, 2, 5, 7, 100]);
    }

    #[test]
    fn servers_say_how_many_members_they_have() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_010;
        // 1 makes a box or a style, 2 is what Discord has there, 3 a column, 6 a text, 7 adds something, 8 an icon, 9 makes a child of a box.
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0x48, cave_test_1),
            (0x50, cave_test_1),
            (0x58, cave_test_1),
            (0x60, cave_test_1),
            (0x68, cave_test_1),
            (0x70, cave_test_7),
            (0x78, cave_test_9),
            (0xf0, cave_test_8),
            (0xaa0, cave_test_6),
            (0xaa8, cave_test_7),
            (0xab0, cave_test_1),
            (0xab8, cave_test_1),
            (0xac0, cave_test_3),
            (0xac8, cave_test_2),
        ];
        let mut h = Here::new(&f, &[(0xad0, 0x18)], &[]);
        h.entries.push(h.at + addr(&raw const cute_cave_server) - addr(&raw const cute_cave));
        let post = [cave_test_4 as *const () as u64];
        h.put(0x9e8, &[post.as_ptr() as u64]);
        h.put(0x9f0, &[4321]);
        let mut t = Table::new(-1isize as _, h.at, &Cave::default());
        t.own_icons(713);
        let from = [0u64, 0, 0, id];
        let mut out = [0u64; 4];
        let mut draw = |h: &mut Here, there: u64| {
            out[0] = there;
            let (r, l) = h.run(0, [out.as_mut_ptr() as u64, from.as_ptr() as u64, 3, 4, 0, 0, 0, 0]);
            assert!(r == out.as_ptr() as u64 && l[0][..5] == [2, r, from.as_ptr() as u64, 3, 4]);
            let said: Vec<String> = l
                .iter()
                .filter(|c| c[0] == 6)
                .map(|c| unsafe { String::from_utf8(std::slice::from_raw_parts(c[2] as *const u8, c[3] as usize).into()).unwrap() })
                .collect();
            (
                l.iter().map(|c| c[0]).filter(|c| *c != 1).collect::<Vec<_>>(),
                said,
                l.iter().find(|c| c[0] == 4).map(|c| c[1..5].to_vec()),
                l.iter().filter(|c| c[0] == 7 && c[2] == r).count(),
            )
        };
        let one = [8, 7, 6, 7, 9, 7, 9, 7];
        let whole = |before: &[u64], below: &[u64]| [&[2], before, &one, &one, &[9, 7, 9, 7, 3], below, &[9, 7, 9]].concat();
        // Nothing is known about it.
        assert_eq!(t.pointed(), None);
        assert_eq!(draw(&mut h, 0).0, [2]);
        assert_eq!((t.pointed(), t.pointed()), (Some(id), None));
        // Not how many are online.
        t.count(id, Some((None, 1234)));
        assert_eq!(draw(&mut h, 0), (whole(&[], &[]), vec!["?".into(), "1,234".into()], None, 0));
        // Below what Discord has there.
        t.count(id, Some((Some(56), 1234)));
        assert_eq!(draw(&mut h, 5), (whole(&[], &[7]), vec!["56".into(), "1,234".into()], None, 1));
        t.count(id, None);
        assert_eq!(draw(&mut h, 5).0, [2]);
    }

    #[test]
    fn lists_of_members_start_with_how_many_there_are() {
        extern "C" fn high(_: *const u64, _: u64) -> f32 {
            40.
        }
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_012;
        // 1 makes a box or a style, 3 centers, 2 adds a box to another one, 7 adds something, 10 has memory.
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0, cave_test_7),
            (0x60, cave_test_1),
            (0x960, cave_test_1),
            (0x968, cave_test_1),
            (0x970, cave_test_1),
            (0x978, cave_test_1),
            (0x980, cave_test_1),
            (0x1108, cave_test_3),
            (0x918, cave_test_2),
            (0x9d0, cave_test_1),
            (0x9d8, cave_test_1),
            (0x9e0, cave_test_more),
        ];
        let mut h = Here::new(
            &f,
            &[(0x1128, 0), (0x1130, 8), (0x1138, 16), (0x1140, 24), (0x1148, 0x88)],
            &[(With::Members, cave_test_4, 0), (With::Member, cave_test_5, 0)],
        );
        h.put(0x1120, &[high as *const () as u64]);
        // Whether it's a server, which one, the heights, and from 24 on: something, the rows, how many. The number for all of them is 88h later.
        let mut rows = [0x11u64, 5, 0x12, 6];
        let mut model = [0u64; 32];
        model[..6].copy_from_slice(&[1, id, 0x7700, 0, rows.as_mut_ptr() as u64, 2]);
        model[20] = 9;
        h.with_rbx(h.entries[0], model.as_ptr() as u64);
        let mut t = Table::new(-1isize as _, h.at, &Cave::default());
        t.own_icons(713);
        let there = [0x7700u64];
        let height = |h: &Here, rc: &[u64; 1], row: u64| {
            let f: extern "C" fn(*const u64, u64) -> f32 =
                unsafe { std::mem::transmute(h.at + addr(&raw const cute_cave_height) - addr(&raw const cute_cave)) };
            f(rc.as_ptr(), row)
        };
        let read = |x: &u64| unsafe { std::ptr::read_volatile(x) };
        let draw = |h: &mut Here| {
            let (r, l) = h.run(2, [1, 2, 3, 4, 0, 0, 0, 0]);
            assert!(r == 4 << 12 && l.len() == 1 && l[0][1..5] == [1, 2, 3, 4]);
            (read(&rows[1]), read(&rows[3]), read(&model[20]))
        };
        let who = |l: &[[u64; 8]]| l.iter().map(|c| c[0]).filter(|c| ![1, 10].contains(c)).collect::<Vec<_>>();
        // Nothing is known about it: Discord's list as it is.
        assert_eq!(draw(&mut h), (5, 6, 9));
        assert_eq!((height(&h, &there, 0), who(&h.run(1, [1, 0, 3, 4, 0, 0, 0, 0]).1)), (40., vec![5]));
        let n = |online: &str, voice: &str| Some([online.to_string(), "1,234".into(), voice.to_string()]);
        t.listed(id, n("56", ""));
        let a = draw(&mut h);
        assert!(a.0 as u32 == 5 && a.0 >> 32 != 0 && a.1 == 6 && a.2 == 9 | 36 << 32);
        // Again: the same.
        assert_eq!(draw(&mut h), a);
        assert_eq!([height(&h, &there, 0), height(&h, &there, 1), height(&h, &[0x7701], 0)], [76., 40., 40.]);
        // Space, both numbers in a line, and the first row.
        let (r, l) = h.run(1, [1, 0, 3, 4, 0, 0, 0, 0]);
        assert_eq!((r, who(&l)), (2 << 12, vec![5, 7, 3, 7, 7, 2, 2]));
        assert!(l.last().unwrap()[1..3] == [2 << 12, 5 << 12] && l[0][1..5] == [1, 0, 3, 4]);
        // The others are left alone.
        assert_eq!(who(&h.run(1, [1, 1, 3, 4, 0, 0, 0, 0]).1), [5]);
        // Somebody in voice: the first row is new, as high as it was.
        t.listed(id, n("56", "1"));
        let b = draw(&mut h);
        assert!(b.0 != a.0 && b.0 as u32 == 5 && b.1 == 6 && b.2 == a.2);
        assert_eq!(who(&h.run(1, [1, 0, 3, 4, 0, 0, 0, 0]).1), [5, 7, 3, 7, 7, 7, 2, 2]);
        // More than fits: a second line, with space above it, and everything is new.
        t.listed(id, Some(["1,234,567".into(), "12,345,678".into(), "1".into()]));
        assert_eq!(draw(&mut h).2, 9 | 70 << 32);
        assert_eq!((height(&h, &there, 0), who(&h.run(1, [1, 0, 3, 4, 0, 0, 0, 0]).1)), (110., vec![5, 7, 3, 7, 7, 2, 7, 3, 7, 2, 2]));
        // Switched off, or not a server.
        t.listed(id, None);
        assert_eq!((draw(&mut h), height(&h, &there, 0)), ((5, 6, 9), 40.));
        t.listed(id, n("56", ""));
        model[0] = 0;
        assert_eq!((h.run(2, [1, 2, 3, 4, 0, 0, 0, 0]).0, height(&h, &there, 0), read(&model[20])), (4 << 12, 40., 9));
        // A list with nobody in it.
        (model[0], model[5]) = (1, 0);
        h.run(2, [1, 2, 3, 4, 0, 0, 0, 0]);
        assert_eq!((read(&rows[1]), read(&model[20])), (5, 9));
    }

    #[test]
    fn cards_say_how_long_somebody_is_in_voice() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_011;
        // 1 makes a box, a style or a text, 2 the other times, 3 puts the top into the card, 5 says how long ago something was, 6 is a text, 7 adds something, 9 makes a child, 10 has memory.
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0, cave_test_7),
            (0x48, cave_test_1),
            (0x50, cave_test_1),
            (0x58, cave_test_1),
            (0x60, cave_test_1),
            (0x68, cave_test_1),
            (0x70, cave_test_7),
            (0x78, cave_test_9),
            (0x9d0, cave_test_9),
            (0x9d8, cave_test_1),
            (0x9e0, cave_test_room),
            (0xaa0, cave_test_6),
            (0xaa8, cave_test_7),
            (0xab0, cave_test_1),
            (0xab8, cave_test_1),
            (0xac0, cave_test_1),
            (0xae8, cave_test_seconds),
        ];
        let mut h = Here::new(&f, &[(0xad8, 0x18), (0xae0, 0x40)], &[(With::Clock, cave_test_2, 0), (With::Card, cave_test_3, 0)]);
        let (clock, frame, given) = (h.entries[0], [0u64, 0, 0, id, 0, 0, 0, 0, 0, 0], [0u64, 0, 0, 0, 0, 0, 77, 88]);
        h.with_rbx(clock, frame.as_ptr() as u64);
        h.entries.push(h.at + addr(&raw const cute_cave_draw) - addr(&raw const cute_cave));
        let mut t = Table::new(-1isize as _, h.at, &Cave::default());
        let who = |l: &[[u64; 8]]| l.iter().map(|c| c[0]).filter(|c| *c != 1).collect::<Vec<_>>();
        let a = [0x1111, given.as_ptr() as u64, 3, 4, 0, 0, 0, 0];
        // When they came isn't known: nothing.
        let (r, l) = h.run(2, a);
        assert!(r == 2 << 12 && who(&l) == [2] && l[0][1..5] == a[..4] && h.read(0xaf0) == 0);
        assert_eq!(who(&h.run(1, a).1), [3]);
        t.set(id, &[], None, 1_700_000_000);
        let (_, l) = h.run(2, a);
        assert!(who(&l) == [2, 5] && l[1][1] == frame.as_ptr() as u64 + 0x40 && l[1][3..5] == [1_700_000_000_000, 0] && h.read(0xaf0) == 66);
        // Below the top, in the same card, and only this once.
        let (r, l) = h.run(1, a);
        assert!(r == 3 << 12 && who(&l) == [3, 10, 9, 7] && l[0][1..5] == a[..4] && l.last().unwrap()[1] == r + 0x10 && h.read(0xaf0) == 0);
        let notes = unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) };
        assert_eq!(notes[..5], [1, 2, u64::MAX, 65, 0x1234567]);
        let mut out = [u64::MAX; 5];
        for (letters, seconds, text) in [
            (false, 65u64, "01:05"),
            (false, 30 * 86400 + 23 * 3600 + 42, "30d 23:00:42"),
            (false, 3600, "01:00:00"),
            (true, 30 * 86400 + 23 * 3600 + 42, "30d 23h 0m 42s"),
            (true, 7, "7s"),
            (true, 60, "1m 0s"),
            (false, 0, "00:00"),
        ] {
            t.letters(letters);
            for below in [0, 1] {
                let notes = [u64::MAX, seconds, below, 0];
                let (_, l) = h.run(3, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 0, 0, 0, 0, 0, 0]);
                let said = l.iter().find(|c| c[0] == 6).unwrap()[3] as usize;
                assert!(
                    said == "In voice for ".len() + text.len()
                        && l.iter().filter(|c| c[0] == 9).count() == 6 - below as usize
                        && crate::pop::duration(seconds, letters) == text
                );
            }
        }
    }

    #[test]
    fn the_voice_panel_says_how_long_you_are_there() {
        let _one = ONE.lock().unwrap();
        // 1 makes a box, a style or a text, 3 puts the name into the panel, 5 says how long ago something was, 6 is a text, 7 adds something, 9 makes a child, 10 is a scope or memory.
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0, cave_test_7),
            (0x48, cave_test_1),
            (0x50, cave_test_1),
            (0x78, cave_test_9),
            (0x9d0, cave_test_9),
            (0x9d8, cave_test_1),
            (0x9e0, cave_test_room),
            (0xdd0, cave_test_room),
            (0xaa0, cave_test_6),
            (0xaa8, cave_test_7),
            (0xab0, cave_test_1),
            (0xab8, cave_test_1),
            (0xae8, cave_test_seconds),
        ];
        let mut h = Here::new(&f, &[], &[(With::Panel, cave_test_3, 0)]);
        h.entries.push(h.at + addr(&raw const cute_cave_draw) - addr(&raw const cute_cave));
        let mut t = Table::new(-1isize as _, h.at, &Cave::default());
        t.panel = true;
        let who = |l: &[[u64; 8]]| l.iter().map(|c| c[0]).filter(|c| *c != 1).collect::<Vec<_>>();
        let a = [0x1111, 0x2222, 3, 4, 0, 0, 0, 0];
        // Not in a voice channel, or without CallTimer: only the name.
        let (r, l) = h.run(0, a);
        assert!(r == 3 << 12 && who(&l) == [3] && l[0][1..5] == a[..4]);
        t.joined(Some(1_700_000_000));
        let (r, l) = h.run(0, a);
        assert!(r == 3 << 12 && who(&l) == [3, 10, 9, 7] && l.last().unwrap()[1] == r + 0x10);
        let notes = unsafe { std::ptr::read_volatile(&raw const cave_test_bytes) }[2..6].to_vec();
        assert_eq!(notes[0], -3i64 as u64);
        // Drawn with the window and the app, which both it and the news about every second need.
        let mut out = [u64::MAX; 5];
        let (r, l) = h.run(1, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 5, 0x77, 0x88, 0, 0, 0]);
        assert_eq!(who(&l), [10, 5, 6, 7, 9]);
        assert!(
            r == out.as_ptr() as u64
                && l[0][1..3] == [0x77, 0x88]
                && l[1][3..5] == [1_700_000_000_000, 0]
                && unsafe { std::ptr::read_volatile(&raw const cave_test_kept) }[..2] == [0x77, 0x88]
        );
        assert_eq!(l.iter().find(|c| c[0] == 6).unwrap()[3], "01:05".len() as u64);
        // Its digits are as wide as each other, once the style and the colour are there, if Discord can do that.
        let (_, l) = h.run(1, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 5, 0x77, 0x88, 0, 0, 0]);
        let plain = l.len();
        h.put(0x8b8, &[cave_test_8 as *const () as u64]);
        let (_, l) = h.run(1, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 5, 0x77, 0x88, 0, 0, 0]);
        assert_eq!((who(&l), l.len()), (vec![10, 5, 8, 6, 7, 9], plain + 1));
        t.joined(None);
        assert_eq!(who(&h.run(0, a).1), [3]);
    }

    #[test]
    fn friends_in_voice_get_a_button_before_the_others() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_021u64;
        // What Discord's functions do here, with places of their own for a style, what a box has, and a list.
        #[repr(C, align(16))]
        struct Things {
            style: [u8; 0x280],
            has: [u8; 0x500],
            theme: [u64; 4],
            colours: [u32; 64],
            app: u64,
            boxes: u64,
            ink: u32,
            said: Vec<String>,
            shown: Vec<[u64; 4]>,
        }
        static mut T: Things =
            Things { style: [0; 0x280], has: [0; 0x500], theme: [0; 4], colours: [0; 64], app: 0, boxes: 0, ink: 0, said: vec![], shown: vec![] };
        #[allow(static_mut_refs)]
        fn t() -> &'static mut Things {
            unsafe { &mut T }
        }
        extern "C" fn same(a: u64) -> u64 {
            a
        }
        extern "C" fn nothing() {}
        extern "C" fn theme(app: u64) -> *const u64 {
            t().app = app;
            t().theme.as_ptr()
        }
        extern "C" fn style(_: u64) -> *mut u8 {
            t().style.as_mut_ptr()
        }
        extern "C" fn has(_: u64) -> *mut u8 {
            t().has.as_mut_ptr()
        }
        unsafe extern "C" fn new(to: *mut u8) {
            unsafe { std::ptr::write_bytes(to, 0xee, 0x280) }
        }
        unsafe extern "C" fn colour(to: *mut u32, c: u32) {
            for i in 0..4 {
                unsafe { *to.add(i) = c + i as u32 }
            }
        }
        extern "C" fn memory(size: usize, _: usize) -> *mut u64 {
            vec![0u64; size.div_ceil(8)].leak().as_mut_ptr()
        }
        unsafe extern "C" fn text(to: *mut [u64; 3], from: u64, n: u64) {
            unsafe {
                *to = [from, n, 0x18];
                t().said.push(String::from_utf8(std::slice::from_raw_parts(from as *const u8, n as usize).into()).unwrap())
            }
        }
        extern "C" fn ink(to: u64, _: u64, c: u32) -> u64 {
            t().ink = c;
            to
        }
        // What has a text in a colour is a date.
        unsafe extern "C" fn child(to: *mut [u64; 4], _: u64) {
            t().boxes += 1;
            unsafe { *to = [if std::mem::take(&mut t().ink) == 0 { 0xb0b } else { 0xda7e }, 1, 2, 3] }
        }
        unsafe extern "C" fn grow(list: *mut [u64; 3]) {
            unsafe {
                let l = &mut *list;
                let v = vec![[0u64; 4]; l[0] as usize + 4].leak();
                std::ptr::copy_nonoverlapping(l[1] as *const [u64; 4], v.as_mut_ptr(), l[2] as usize);
                *l = [v.len() as u64, v.as_ptr() as u64, l[2]]
            }
        }
        unsafe extern "C" fn all(r: u64, b: u64, list: *const [u64; 3]) -> u64 {
            assert_eq!((r, b), (0x1111, 0x2222));
            t().shown = unsafe { std::slice::from_raw_parts((*list)[1] as *const [u64; 4], (*list)[2] as usize) }.to_vec();
            r
        }
        macro_rules! f {
            ($x:expr) => {
                unsafe { std::mem::transmute::<*const (), unsafe extern "C" fn()>($x as *const ()) }
            };
        }
        let f = vec![
            (0x48, f!(same)),
            (0x50, f!(same)),
            (0x60, f!(nothing)),
            (0x70, f!(same)),
            (0xf0, f!(nothing)),
            (0x990, f!(nothing)),
            (0x998, f!(nothing)),
            (0x9a0, f!(nothing)),
            (0x9a8, f!(text)),
            (0x9b0, f!(child)),
            (0x9b8, f!(style)),
            (0x9d0, f!(nothing)),
            (0x9d8, f!(nothing)),
            (0x9e0, f!(memory)),
            (0xa70, f!(nothing)),
            (0xde0, f!(theme)),
            (0xe00, f!(colour)),
            (0xe08, f!(new)),
            (0xe20, f!(has)),
            (0xe68, f!(grow)),
        ];
        let with = [1u64, id];
        let frame = [0u64, id, 0x77, with.as_ptr() as u64];
        let f =
            [f, vec![(0x58, f!(same)), (0x68, f!(same)), (0x78, f!(same)), (0xaa0, f!(text)), (0xaa8, f!(same)), (0xab0, f!(same)), (0xab8, f!(ink))]].concat();
        let mut h = Here::new(
            &f,
            &[
                (0x1000, 0x20),
                (0x958, 24),
                (0x9c0, 0x27d),
                (0xde8, 0x10),
                (0xdf0, 0x14),
                (0xdf8, 0x88),
                (0xe10, 0x498),
                (0xe18, 0x408),
                (0xe28, 0xf0),
                (0xe30, 0x238),
                (0xe38, 0x130),
                (0xe40, 0x150),
                (0xe48, 0x18),
                (0xe50, 0x1c),
                (0xe58, 8),
                (0xe60, 16),
                (0xe70, 0x1e8),
            ],
            &[(With::Friend, f!(all), 0), (With::Dm, f!(same), 0)],
        );
        let (entry, dm) = (h.entries[0], h.entries.remove(1));
        h.with_rbx(entry, frame.as_ptr() as u64);
        for i in 0..64 {
            t().colours[i] = i as u32 * 0x100
        }
        let had = [[1u64, 1, 1, 1], [2, 2, 2, 2]];
        let run = |h: &mut Here, room: u64| {
            let mut v = vec![[0u64; 4]; room.max(2) as usize];
            v[..2].copy_from_slice(&had);
            let mut list = [room, v.as_mut_ptr() as u64, 2];
            (t().style, t().has, t().app) = ([0; 0x280], [0; 0x500], 0);
            assert_eq!(h.run(1, [0x1111, 0x2222, &raw mut list as u64, 0, 0, 0, 0, 0]).0, 0x1111);
            t().shown.clone()
        };
        // Nobody we know, or not in voice: as without us.
        assert_eq!(run(&mut h, 2), had);
        h.icons(id, &[(290, DMS, 16, 0x45a3_6601), (291, MEMBERS, 16, VOICE)]);
        assert_eq!(run(&mut h, 2), had);
        // In voice, with and without room in the list, and with each kind of theme.
        h.icons(id, &[(290, DMS, 16, 0x45a3_6601), (291, DMS | MEMBERS, 16, VOICE)]);
        for (room, kind, behind) in [(2, 0u64, 0), (8, 1, 0x70), (3, 2, 0x10)] {
            t().theme = [0, 0, kind, t().colours.as_ptr() as u64 - behind];
            assert_eq!(run(&mut h, room), [[0xb0b, 1, 2, 3], had[0], had[1]]);
            assert_eq!(t().app, 0x77);
            let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
            let own = |b: &[u8], at: usize, c: u32| (0..4).all(|i| word(b, at + i * 4) == c + i as u32);
            let s = &t().style;
            assert!(word(s, 0x88) == 1 && own(s, 0x8c, 0x400) && word(s, 0x150) == 0 && own(s, 0x158, 0x600) && s[0x168..0x198].iter().all(|b| *b == 0));
            assert!(
                [0x1ec, 0x1f4].iter().all(|a| word(s, *a) == 36f32.to_bits())
                    && word(s, 0x1e8) == 0
                    && (0..4).all(|i| word(s, 0x134 + i * 8) == 9999f32.to_bits())
            );
            assert_eq!((s[0x279], s[0x27c], s[0x27d], s[0xf0], s[0xf8], word(s, 0xf4), word(s, 0x238)), (4, 4, 5, 1, 1, 0, u32::MAX));
            // Pointed at, and its row.
            let long = |at: usize| u64::from_le_bytes(t().has[at..at + 8].try_into().unwrap());
            let kept = |at: usize| unsafe { std::slice::from_raw_parts(long(at) as *const u8, 0x280) };
            assert!(word(kept(0x498), 0x88) == 1 && own(kept(0x498), 0x8c, 0x500) && kept(0x498)[0x150] == 0xee && kept(0x498)[0x27f] == 0xee);
            assert!(
                own(kept(0x420), 0x158, 0x700)
                    && kept(0x420)[0x88] == 0xee
                    && unsafe { std::slice::from_raw_parts(long(0x408) as *const u8, long(0x410) as usize) } == b"friend-row"
            );
        }
        // With a friend request, too: its date comes first.
        let mut table = Table::dated(h.at);
        assert!(table.date(id, Some(1_700_000_000)));
        t().said.clear();
        for room in [2, 3, 4, 8] {
            assert_eq!(run(&mut h, room), [[0xda7e, 1, 2, 3], [0xb0b, 1, 2, 3], had[0], had[1]])
        }
        assert_eq!(t().said[t().said.len() - 2..], [crate::server::day(1_700_000_000), crate::server::moment(1_700_000_000, "F").unwrap()]);
        table.date(id, None);
        assert_eq!(run(&mut h, 2), [[0xb0b, 1, 2, 3], had[0], had[1]]);
        // Elsewhere it's only an icon with those colours.
        h.entries.push(h.at + addr(&raw const cute_cave_draw) - addr(&raw const cute_cave));
        (t().style, t().has) = ([0; 0x280], [0; 0x500]);
        let (notes, mut out) = ([291u64 | (MEMBERS as u64) << 16 | 16 << 24 | (VOICE as u64) << 32, id, 0, 1], [u64::MAX; 5]);
        h.run(2, [out.as_mut_ptr() as u64, notes.as_ptr() as u64, 0, 0x66, 0x99, 0, 0, 0]);
        assert!(
            t().app == 0x99 && t().style[0x88] == 1 && t().style[0x1ec..0x1f0] == [0; 4] && t().has[0x498..0x4a0] != [0; 8] && t().has[0x408..0x428] == [0; 32]
        );
        assert!(unsafe { std::ptr::read_volatile(&out[0]) } == 0xb0b);
        // Next to a name in direct messages: without the app nobody asks for a theme, and then with that of the row's function.
        h.with_rbx(dm, frame.as_ptr() as u64);
        for app in [0, 0x77] {
            if app != 0 {
                h.put(0xfd0, &[16])
            }
            (t().style, t().has, t().app, t().boxes) = ([0; 0x280], [0; 0x500], 0, 0);
            h.icons(id, &[(290, DMS, 16, 0x45a3_6601), (291, DMS, 16, VOICE)]);
            assert_eq!(h.run(3, [0x1111, 0x2222, 0x3333, 0, 0, 0, 0, 0]).0, 0x1111);
            assert!(t().app == app && t().boxes == 2 && (t().style[0x88] == 1) == (app != 0));
        }
    }

    #[test]
    fn friend_requests_have_a_date_before_the_buttons() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_033u64;
        static mut THEME: [u64; 4] = [0; 4];
        static mut SHOWN: Vec<[u64; 4]> = vec![];
        extern "C" fn theme(app: u64) -> *const u64 {
            assert_eq!(app, 0x77);
            &raw const THEME as _
        }
        unsafe extern "C" fn child(to: *mut [u64; 4], _: u64) {
            unsafe { *to = [0xda7e, 1, 2, 3] }
        }
        unsafe extern "C" fn all(r: u64, b: u64, list: *const [u64; 3]) -> u64 {
            assert_eq!((r, b), (0x1111, 0x2222));
            unsafe { SHOWN = std::slice::from_raw_parts((*list)[1] as *const [u64; 4], (*list)[2] as usize).to_vec() };
            r
        }
        macro_rules! f {
            ($x:expr) => {
                unsafe { std::mem::transmute::<*const (), unsafe extern "C" fn()>($x as *const ()) }
            };
        }
        // 1 makes a box or drops something, 2 an id, 3 a text, 4 a tooltip, 5 a colour, 7 adds a child, 8 a text, 9 is a text style, 10 a style.
        let f: Vec<(usize, unsafe extern "C" fn())> = vec![
            (0x48, cave_test_1),
            (0x50, cave_test_1),
            (0x58, cave_test_1),
            (0x60, cave_test_1),
            (0x68, cave_test_1),
            (0x70, cave_test_7),
            (0x78, cave_test_1),
            (0x990, cave_test_2),
            (0x998, cave_test_4),
            (0x9a8, cave_test_3),
            (0x9b0, f!(child)),
            (0x9b8, cave_test_room),
            (0xa70, cave_test_1),
            (0xaa0, cave_test_3),
            (0xaa8, cave_test_8),
            (0xab0, cave_test_9),
            (0xab8, cave_test_5),
            (0xde0, f!(theme)),
            (0xe68, cave_test_1),
        ];
        let colours: Vec<u32> = (0..16).map(|i| 0x1000 + i).collect();
        let frame = [0u64, id, 0x77];
        let mut h = Here::new(&f, &[(0x1000, 0x20), (0x1008, 35), (0x9c8, 0x10), (0xe28, 0x40), (0xe58, 8), (0xe60, 16)], &[(With::Friend, f!(all), 0)]);
        h.with_rbx(h.entries[0], frame.as_ptr() as u64);
        unsafe { THEME = [0, 0, 0, colours.as_ptr() as u64] }
        let had = [[1u64, 1, 1, 1], [2, 2, 2, 2]];
        let run = |h: &mut Here, n: usize| {
            let mut v = vec![[0u64; 4]; 3];
            v[..n].copy_from_slice(&had[..n]);
            let mut list = [3, v.as_mut_ptr() as u64, n as u64];
            let (r, l) = h.run(1, [0x1111, 0x2222, &raw mut list as u64, 0, 0, 0, 0, 0]);
            assert_eq!(r, 0x1111);
            #[allow(static_mut_refs)]
            (unsafe { SHOWN.clone() }, l)
        };
        let mut t = Table::dated(h.at);
        // Nobody who asked, or not anymore: as without us.
        assert!(!t.date(id, None) && run(&mut h, 2) == (had.to_vec(), vec![]));
        assert!(t.date(id + 1, Some(5)) && run(&mut h, 2) == (had.to_vec(), vec![]));
        for (secs, n) in [(1_700_000_000, 2), (1_500_000_000, 0), (1_500_000_000, 1)] {
            assert!(t.date(id, Some(secs)));
            let (shown, l) = run(&mut h, n);
            assert_eq!(shown, [&[[0xda7e, 1, 2, 3]], &had[..n]].concat());
            let who = |w: u64| l.iter().filter(|c| c[0] == w).collect::<Vec<_>>();
            let said: Vec<String> =
                who(3).iter().map(|c| unsafe { String::from_utf8(std::slice::from_raw_parts(c[2] as *const u8, c[3] as usize).into()).unwrap() }).collect();
            assert_eq!(said, [crate::server::day(secs), crate::server::moment(secs, "F").unwrap()]);
            // In small letters with the theme's colour, one tooltip and one id, and as wide as it is.
            assert!(who(9)[0][3] as u32 == 35 && who(5)[0][3] as u32 == 0x1008 && who(4).len() == 1 && who(2).len() == 1);
            assert_eq!(
                unsafe {
                    let b = std::ptr::read_volatile(&raw const cave_test_bytes);
                    [b[8], b[9]]
                },
                [1, 1]
            );
        }
        t.date(id, None);
        assert_eq!(run(&mut h, 2), (had.to_vec(), vec![]));
        // Most of the table is for others, but who had a place keeps it.
        assert!((0..510).all(|i| t.date(1000 + i, Some(5))) && !t.date(5000, Some(5)) && t.date(id, Some(5)) && !t.date(0, Some(5)));
        t.dates = None;
        assert!(!t.date(id, Some(5)));
    }

    #[test]
    fn voice_channels_that_cannot_be_joined_open_like_text() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_033u64;
        static mut CHANNEL: [u64; 24] = [0; 24];
        unsafe extern "C" fn find(map: u64, id: *const u64) -> *const u64 {
            assert_eq!(map, 0x5555);
            if unsafe { *id } == 9 {
                std::ptr::null()
            } else {
                &raw const CHANNEL as _
            }
        }
        let mut h =
            Here::new(&[], &[(0xe78, 0xbc)], &[(With::Kind, unsafe { std::mem::transmute::<*const (), unsafe extern "C" fn()>(find as *const ()) }, 0)]);
        unsafe {
            let c = &mut *(&raw mut CHANNEL);
            for (i, x) in c.iter_mut().enumerate() {
                *x = 0x0002_0002_0000_0000 | i as u64
            }
        }
        let own = &raw const CHANNEL as u64;
        let open = |h: &mut Here, id: u64| h.run(0, [0x5555, &raw const id as u64, 0, 0, 0, 0, 0, 0]).0;
        assert_eq!((open(&mut h, id), open(&mut h, 9)), (own, 0));
        // An icon alone changes nothing.
        h.icons(id, &[(290, super::CHANNEL, 20, 0), (291, END, 16, VOICE)]);
        assert_eq!(open(&mut h, id), own);
        assert_eq!((look(&OPENS_PAGE), look(&BARE_PAGE)), (CLOSED, BARE));
        h.icons(id, &[(290, super::CHANNEL, 20, 0), (291, 0, 0, CLOSED)]);
        let r = open(&mut h, id);
        assert_eq!(r, (h.at + CODE + 0xe80) as u64);
        // The same but for its kind, and Discord's own stays as it is.
        let (a, b) = unsafe { (*(&raw const CHANNEL), *(r as *const [u64; 24])) };
        assert!(a[..23] == b[..23] && a[23] == 0x0002_0002_0000_0017 && b[23] == 0x0002_0000_0000_0017);
        assert_eq!((open(&mut h, 9), open(&mut h, 7)), (0, own));
    }
    #[test]
    fn texts_are_never_changed_in_place() {
        let mut t = Texts::default();
        let mut m = vec![0u8; TEXTS * 4 + HALF * 2];
        let mut put = |w: Vec<(usize, Vec<u8>)>| {
            let at: Vec<usize> = w.iter().map(|x| x.0).collect();
            for (a, b) in w {
                m[a..][..b.len()].copy_from_slice(&b)
            }
            (m.clone(), at)
        };
        let read = |m: &[u8], i: usize| {
            let n = |a: usize| u32::from_le_bytes(m[a..][..4].try_into().unwrap()) as usize;
            let a = n(i * 4);
            if a == 0 {
                String::new()
            } else {
                String::from_utf8(m[a + 4..][..n(a)].into()).unwrap()
            }
        };
        let (now, _) = put(t.start());
        assert_eq!((1..=6).map(|i| read(&now, i)).collect::<Vec<_>>(), FIXED);
        assert!(put(t.set(1, "")).1.is_empty());
        assert_eq!((read(&put(t.set(1, "one")).0, 7), read(&put(t.set(2, "two")).0, 8)), ("one".into(), "two".into()));
        // The same again is nothing to do; another one goes somewhere else.
        assert!(put(t.set(1, "one")).1.is_empty());
        let (mut last, long) = (0, "x".repeat(5000));
        for i in 0..300 {
            let (m, at) = put(t.set(1, &format!("{i}{long}")));
            assert!(read(&m, 7) == format!("{i}{long}") && read(&m, 8) == "two" && read(&m, 5) == "VR" && at[0] != last);
            last = at[0];
        }
        assert_eq!(read(&put(t.set(1, "")).0, 7), "");
        // What an icon does.
        let x = |name, places, color| look(&Icon { name, places, size: 16, color });
        assert_eq!((x("VoiceNormal", DMS, PLAIN), x("VoiceNormal", END, PLAIN), x("Crown", DMS, 0xff), x("EyeSlash", END, PLAIN)), (VOICE, 0, 0xffff, HIDDEN));
        for (i, p) in shapes::PLATFORMS.iter().enumerate() {
            assert_eq!(x(p.0, MEMBERS, 0x45a366), 0x45a3_6600 | (i as u32 + 1))
        }
    }

    #[test]
    fn voice_rows_get_icons_and_dots() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_004;
        // The end of the row is at 0x40 in the item, and has nothing or something of Discord's.
        let mut item = [0u64; 32];
        let mut h = Here::new(
            &[
                (0x30, cave_test_9),
                (0x38, cave_test_9),
                (0x48, cave_test_1),
                (0x50, cave_test_2),
                (0x58, cave_test_3),
                (0x60, cave_test_4),
                (0x68, cave_test_5),
                (0x70, cave_test_6),
                (0x78, cave_test_7),
                (0xf0, cave_test_8),
            ],
            &[(0x80, 0x40), (0x40, 0x10)],
            &[(With::EndOfRow, cave_test_2, 0)],
        );
        h.icons(id, &[(290, CHANNEL, 20, 0), (291, END, 20, 0)]);
        let row = h.at + TABLE + (id.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50) as usize * ROW;
        for (what, own, calls) in [
            (0, 0, vec![2]),
            (2, 0, vec![2, 1, 2, 3, 4, 5, 4, 8, 6, 7]),
            (1, 1, vec![2, 1, 2, 3, 4, 5, 6, 9, 9, 6, 7]),
            (3, 1, vec![2, 1, 2, 3, 4, 5, 6, 4, 8, 6, 9, 9, 6, 7]),
        ] {
            item[8] = own;
            h.put(0x88, &[what]);
            h.put(0xd0, &[row as u64]);
            let at = item.as_ptr() as u64;
            let (r, l) = h.run(0, [at, 2, 3, 4, 0, 0, 0, 0]);
            assert_eq!(l.iter().map(|c| c[0]).collect::<Vec<_>>(), calls);
            assert!(l[0][1..5] == [at, 2, 3, 4]);
            if what > 0 {
                assert!(r == at && l.last().unwrap()[1] == at + 0x40)
            }
        }
    }
    #[test]
    fn hidden_voice_rows_look_muted() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_007;
        let mut channel = [0u64; 0x24];
        channel[0xd8 / 8] = id;
        let mut h =
            Here::new(&[], &[(0xd8, 0xd8), (0xe8, 0x104)], &[(With::Row, cave_test_row, 0), (With::Look, cave_test_2, 0), (With::EndOfRow, cave_test_3, 0)]);
        let a = [1, channel.as_ptr() as u64, 3, 4, 5, 6, 7, 8];
        for (icons, look) in [(None, false), (Some(END), false), (Some(MUTED), true)] {
            if let Some(p) = icons {
                h.icons(id, &[(290, p, 20, 0)])
            }
            // While the row is made, it asks for the look.
            unsafe { cave_test_line = h.entries[1] }
            let (_, l) = h.run(0, a);
            assert_eq!(l.iter().map(|c| c[0]).collect::<Vec<_>>(), if look { vec![100, 100] } else { vec![100, 2, 100] });
            assert!(l[0][1..5] == a[..4] && channel[0x100 / 8] == 0);
        }
        // Not the one that's selected, and nothing at the end just for that.
        h.put(0x88, &[4]);
        assert_eq!([0, 1].map(|selected| h.run(1, [2, 0, selected, 0, 0, 0, 0, 0]).0), [1, 0]);
        assert_eq!(h.run(2, a).1.len(), 1);
    }
    #[test]
    fn a_link_to_a_voice_channel_joins_it_if_wanted() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_055;
        let mut h = Here::new(&[(0xfe8, cave_test_2), (0x908, cave_test_3)], &[], &[(With::Go, cave_test_1, 0)]);
        // What it is, .., the channel.
        let link = |what: u64, id: u64| [what, 1, 77, 0, 0, id];
        for (wanted, l, joins) in [
            (0, link(8, id), false),
            (0, link(8, 0), false),
            (id, link(9, id), false),
            (id, link(8, 5), false),
            (id, link(8, id), true),
            (0, link(8, id), false),
        ] {
            if wanted != 0 {
                h.put(0xfe0, &[wanted])
            }
            let args = [11, l.as_ptr() as u64, 0, 0, 15, 16, 17, 18];
            let (_, c) = h.run(0, args);
            assert_eq!(c.len(), 1);
            if joins {
                assert_eq!(c[0][..4], [2, 11, id, 16])
            } else {
                assert!(c[0][0] == 1 && c[0][1..5] == args[..4])
            }
            // Once.
            assert_eq!(h.read(0xfe0), if joins { 0 } else { wanted });
        }
        // A call in a direct message, which has no server.
        let l = |id: u64| [8, 0, 0, 0, 0, id];
        let mut h = Here::new(&[(0xfe8, cave_test_2), (0x908, cave_test_3), (8, cave_test_4)], &[], &[(With::Go, cave_test_1, 0)]);
        let t = Table::new(-1isize as _, h.at, &Cave { functions: vec![(8, 1)], ..Default::default() });
        assert!(!t.join(id, false) && h.read(0xfe0) == 0 && t.join(id, true) && h.read(0xfe0) == id | 1 << 63);
        for (l, joins) in [(l(5), false), (l(id), true), (l(id), false)] {
            let args = [11, l.as_ptr() as u64, 0, 0, 15, 16, 17, 18];
            let (_, c) = h.run(0, args);
            assert_eq!(c.len(), 1);
            if joins {
                assert_eq!((c[0][0], &c[0][2..5]), (4, &[id, 15, 16][..]))
            } else {
                assert!(c[0][0] == 1 && c[0][1..5] == args[..4])
            }
        }
        assert_eq!(h.read(0xfe0), 0);
        // Not any more.
        let t = Table { joins: true, ..t };
        for call in [true, false] {
            assert!(t.join(id, call));
            t.stay(5);
            assert_ne!(h.read(0xfe0), 0);
            t.stay(id);
            assert_eq!(h.read(0xfe0), 0)
        }
        // A profile, wherever it's to go.
        let l = link(9, 1);
        h.put(0xff8, &[id]);
        for user in [id, 0] {
            let args = [11, l.as_ptr() as u64, 1, 1, 15, 16, 17, 18];
            let (_, c) = h.run(0, args);
            assert_eq!(c.len(), 1);
            if user != 0 {
                assert!(c[0][..5] == [3, 11, id, 0, 0] && c[0][6] == 15)
            } else {
                assert!(c[0][0] == 1 && c[0][1..5] == args[..4])
            }
        }
    }
    #[test]
    fn a_small_profile_opens_next_to_something() {
        let _one = ONE.lock().unwrap();
        let (id, guild) = (600_000_000_000_000_056, 77);
        let mut h = Here::new(&[(0xfe8, cave_test_2), (0x908, cave_test_3), (0x880, cave_test_popout)], &[], &[(With::Go, cave_test_1, 0)]);
        let l = [8u64, 1, 77, 0, 0, 5];
        let args = [11, l.as_ptr() as u64, 1, 1, 15, 16, 17, 18];
        // As `Table::popout` writes it.
        let by = [100.5f32, 20., 240., 40.].map(|x| x.to_bits() as u64);
        for guild in [guild, 0] {
            h.put(0x888, &[guild, 1 | by[0] << 32, by[1] | by[2] << 32, by[3]]);
            h.put(0xff8, &[id]);
            let (_, c) = h.run(0, args);
            assert_eq!(c.len(), 1);
            assert_eq!(c[0][..5], [13, 11, id, (guild != 0) as u64, guild]);
            let kept = unsafe { *(&raw const cave_test_kept) };
            assert!(kept[..2] == [0, 0] && kept[3..7] == [0, 0, 15, 16], "{kept:x?}");
            assert_eq!(kept[8..11], [1 | by[0] << 32, by[1] | by[2] << 32, by[3]]);
            // Once: then it's the whole one again, or where Discord goes.
            assert_eq!((h.read(0xff8), h.read(0x890) as u32), (0, 0));
            h.put(0xff8, &[id]);
            assert_eq!(h.run(0, args).1[0][..5], [3, 11, id, 0, 0]);
            assert_eq!(h.run(0, args).1[0][..5], [1, 11, args[1], 1, 1]);
        }
    }
    #[test]
    fn a_conversation_opens_instead_of_a_link() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_057;
        let mut h =
            Here::new(&[(0xfe8, cave_test_2), (0x908, cave_test_3), (0x880, cave_test_popout), (0x8b0, cave_test_5)], &[], &[(With::Go, cave_test_1, 0)]);
        let has = |f: &[usize]| Table::new(-1isize as _, h.at, &Cave { functions: f.iter().map(|f| (*f, 1)).collect(), ..Default::default() });
        assert!(!has(&[0x908]).message(id) && h.read(0xff8) == 0);
        let t = has(&[0x908, 0x880, 0x8b0]);
        let l = [8u64, 1, 77, 0, 0, 5];
        let args = [11, l.as_ptr() as u64, 1, 1, 15, 16, 17, 18];
        // Once; then it's a profile again, or where Discord goes.
        assert!(t.message(id));
        let (_, c) = h.run(0, args);
        assert!(c.len() == 1 && c[0][..4] == [5, 11, id, 16], "{c:x?}");
        assert_eq!((h.read(0xff8), h.read(0x890) as u32), (0, 0));
        assert_eq!(h.run(0, args).1[0][..5], [1, 11, args[1], 1, 1]);
        // What was asked last counts, and nothing if it never went there.
        assert!(t.message(5) && t.profile(id));
        assert_eq!(h.run(0, args).1[0][..5], [3, 11, id, 0, 0]);
        assert!(t.message(id));
        t.stay(5);
        assert_eq!(h.read(0xff8), id);
        t.stay(id);
        assert_eq!(h.run(0, args).1[0][..5], [1, 11, args[1], 1, 1]);
    }
    #[test]
    fn channels_with_a_page_have_nothing_around_it() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_044;
        let mut h =
            Here::new(&[], &[], &[(With::No, cave_test_1, 0), (With::No, cave_test_2, 1), (With::Header, cave_test_3, 0), (With::Home, cave_test_4, 0)]);
        for (look, bare) in [(None, false), (Some(0), false), (Some(VOICE), false), (Some(0xffff), false), (Some(CLOSED), true), (Some(BARE), true)] {
            if let Some(l) = look {
                h.icons(id, &[(290, super::CHANNEL, 20, 0), (291, 0, 0, l)])
            }
            // Asked about others, Discord answers.
            for (entry, args) in [(0, [1, id, 3, 4, 5, 6, 7, 8]), (1, [id, 2, 3, 4, 5, 6, 7, 8])] {
                let (r, l) = h.run(entry, args);
                if bare {
                    assert!(r == 0 && l.is_empty(), "{look:?}")
                } else {
                    assert!(l.len() == 1 && l[0][1..5] == args[..4], "{look:?}")
                }
                let (_, l) = h.run(entry, args.map(|a| if a == id { 9 } else { a }));
                assert_eq!(l.len(), 1);
            }
            // It's always Discord that makes the header.
            for (some, which) in [(1, id), (1, 9), (0, id)] {
                let (_, l) = h.run(2, [1, 2, some, which, 5, 6, 7, 8]);
                assert_eq!(l.iter().map(|l| l[1..5].to_vec()).collect::<Vec<_>>(), [[1, 2, if bare && which == id { 0 } else { some }, which]], "{look:?}");
                // What's open is noted, unless there's nothing.
                assert_eq!(h.read(0x900), if some == 1 { which } else { 9 });
            }
            let (_, l) = h.run(3, [1, 2, 3, 4, 5, 6, 7, 8]);
            assert!(l.len() == 1 && l[0][..5] == [4, 1, 2, 3, 4] && h.read(0x900) == 1);
        }
    }
    #[test]
    fn the_favorites_are_noted_when_discord_asks() {
        let _one = ONE.lock().unwrap();
        // One that says no (only the lowest byte counts), and one that says yes.
        let mut h = Here::new(&[], &[], &[(With::Favorites, cave_test_1, 0), (With::Favorites, cave_test_seconds, 0)]);
        assert_eq!(h.read(0x8a8), 0);
        for (entry, who, says) in [(1, 5, 1), (0, 1, 0x1000), (1, 5, 1), (1, 5, 1), (0, 1, 0x1000)] {
            let (r, l) = h.run(entry, [1, 2, 3, 4, 5, 6, 7, 8]);
            assert_eq!((r, l.len(), &l[0][..5]), (says, 1, &[who, 1, 2, 3, 4][..]));
            assert_eq!(h.read(0x8a8), says & 0xff);
        }
    }
    #[test]
    fn voice_channels_that_cannot_be_joined_have_no_chat_button() {
        let _one = ONE.lock().unwrap();
        let id = 600_000_000_000_000_008;
        let mut channel = [0u64; 0x24];
        channel[0xd8 / 8] = id;
        let mut h = Here::new(&[], &[(0xd8, 0xd8), (0xdd8, 0x146)], &[(With::Row, cave_test_row, 0), (With::Chat, cave_test_2, 0)]);
        // What Discord does in the row: the check, and then whether it's "no button". Its rbp is 0x146 before what it checks.
        static mut SEEN: [u8; 2] = [0, 0];
        let seen = &raw mut SEEN as u64;
        let mut b = vec![0x55, 0x48, 0xbd];
        b.extend((seen - 0x146).to_le_bytes());
        b.extend([0x48, 0xb8]);
        b.extend((h.entries[1] as u64).to_le_bytes());
        b.extend([0xff, 0xd0, 0x0f, 0x95, 0xc0, 0x88, 0x85]);
        b.extend(0x147u32.to_le_bytes());
        b.extend([0x5d, 0xc3]);
        h.with_rbx(h.entries[1], 0);
        let at = h.entries[2];
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), at as *mut u8, b.len()) }
        for (icons, own, none) in
            [(None, 0, 0), (None, 1, 1), (Some((MUTED, 0)), 0, 0), (Some((END, CLOSED)), 0, 1), (Some((0, CLOSED)), 0, 1), (Some((0, CLOSED)), 1, 1)]
        {
            if let Some((place, look)) = icons {
                h.icons(id, &[(290, super::CHANNEL, 20, 0), (291, place, 0, look)])
            }
            unsafe {
                *(&raw mut SEEN) = [own, 9];
                cave_test_line = at
            }
            h.run(0, [1, channel.as_ptr() as u64, 3, 4, 5, 6, 7, 8]);
            assert_eq!(unsafe { *(&raw const SEEN) }, [own, none], "{icons:?}");
            assert_eq!(h.read(0x88) & 0xff, 0);
        }
    }
    fn channel_look(c: &[u64]) -> (u16, u8) {
        let b: Vec<u8> = c.iter().flat_map(|x| x.to_le_bytes()).collect();
        (u16::from_le_bytes([b[0xfe], b[0xff]]), b[0x104])
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let mut c = Cave::default();
        c.tools(&pe).unwrap();
        c.names(&pe).unwrap();
        c.own_icons(&pe).unwrap();
        c.text_rows(&pe).unwrap();
        assert!(c.values.iter().any(|v| v.0 == 0x1100));
        c.dots(&pe).unwrap();
        c.text_dots(&pe).unwrap();
        c.looks(&pe).unwrap();
        c.messages(&pe).unwrap();
        c.dms(&pe).unwrap();
        c.profiles(&pe).unwrap();
        c.badges(&pe).unwrap();
        c.account(&pe).unwrap();
        c.small_profiles(&pe).unwrap();
        println!("small profiles {:x?} {:x?}", c.calls[c.calls.len() - 2..].iter().map(|c| (c.at, c.to)).collect::<Vec<_>>(), c.values.last());
        c.embeds(&pe).unwrap();
        c.tips(&pe).unwrap();
        c.avatars(&pe).unwrap();
        println!("digits {:x?}", c.functions.iter().find(|f| f.0 == 0x8b8).unwrap());
        c.stacks(&pe).unwrap();
        c.servers(&pe).unwrap();
        c.rich(&pe).unwrap();
        println!("tooltip {:x?} {:x?}", c.calls.last().map(|c| (c.at, c.to)), c.values.last());
        c.times(&pe).unwrap();
        c.pictures(&pe).unwrap();
        c.open_pictures(&pe).unwrap();
        for x in &c.calls[c.calls.len() - 3..] {
            println!("picture of a direct message {:x} -> {:x} {}", x.at, x.to, x.place)
        }
        c.panel(&pe).unwrap();
        c.colours(&pe).unwrap();
        assert_eq!(c.values.iter().filter(|v| matches!(v.0, 0xfd0 | 0xfd8)).count(), 2);
        c.friends(&pe).unwrap();
        c.members(&pe).unwrap();
        println!(
            "members {:x?} {:x?} {:x?}",
            c.calls.iter().filter(|c| matches!(c.with, With::Members | With::Member)).map(|c| (c.at, c.to)).collect::<Vec<_>>(),
            c.height,
            c.values.iter().filter(|v| (0x1100..0x1150).contains(&v.0)).collect::<Vec<_>>()
        );
        assert_eq!(c.values.iter().filter(|v| matches!(v.0, 0x1140 | 0x1148)).count(), 2);
        c.mentions(&pe).unwrap();
        c.dates(&pe).unwrap();
        let mono = c.values.iter().find(|v| v.0 == 0x1008).unwrap().1;
        println!("dates {:x?}, style {mono}", c.values.last());
        assert!(mono > 13);
        assert!(["VoiceNormal", "Stage", "Lock"].iter().all(|n| c.numbers.contains_key(*n)));
        c.openings(&pe).unwrap();
        c.chats(&pe).unwrap();
        let x = c.calls.last().unwrap();
        println!("chat button {:x} {:02x?}", x.at, x.old);
        c.joining(&pe).unwrap();
        c.joining_calls(&pe).unwrap();
        println!("calls {:x?}", c.functions.last());
        c.profile_links(&pe).unwrap();
        println!("profile {:x?}", c.functions.last());
        c.profile_popouts(&pe).unwrap();
        println!("small profile {:x?}", c.functions.last());
        c.conversations(&pe).unwrap();
        println!("conversation {:x?}", c.functions.last());
        println!(
            "go {:x?} {:x?}",
            c.calls.iter().filter(|c| matches!(c.with, With::Go)).map(|c| (c.at, c.to)).collect::<Vec<_>>(),
            c.functions.iter().find(|f| f.0 == 0xfe8)
        );
        c.header(&pe).unwrap();
        c.home(&pe).unwrap();
        c.favorites(&pe).unwrap();
        println!("favorites {:x?}", c.calls.iter().filter(|c| matches!(c.with, With::Favorites)).map(|c| (c.at, c.to)).collect::<Vec<_>>());
        c.bare(&pe).unwrap();
        println!("bare {:x?}", c.calls.iter().filter(|c| matches!(c.with, With::No | With::Header)).map(|c| (c.at, c.to, c.place)).collect::<Vec<_>>());
        println!("openings {:x?}", c.calls.iter().filter(|c| matches!(c.with, With::Kind)).map(|c| (c.at, c.to)).collect::<Vec<_>>());
        println!(
            "{:x?}",
            c.values
                .iter()
                .chain(&c.functions.iter().map(|f| (f.0, f.1 as u64)).collect::<Vec<_>>())
                .filter(|v| (0xde0..0xe80).contains(&v.0))
                .collect::<Vec<_>>()
        );
        println!("{:x?} {:x?}", c.functions, c.values);
        let (b, p) = c.place(pe.base, pe.base + 0x3000_0000).unwrap();
        // Two things in one place would be one of them called instead of the other.
        let mut slots: Vec<_> = c.functions.iter().map(|f| f.0).chain(c.values.iter().map(|v| v.0)).collect();
        slots.sort();
        for w in slots.windows(2) {
            assert!(w[0] + 8 <= w[1], "{:x} and {:x}", w[0], w[1])
        }
        // Nor may our code keep something of its own where one of them is.
        let kept = Regex::new(
            r"(?m)^\s*(?:\d:\s*)?(?:mov|movss|movsd|movups|movaps|movd|movq|inc|dec|add|sub|and|or|xchg)\s+(?:\w+ ptr )?\[rip \+ D \+ (0x[0-9a-f]+)\]",
        )
        .unwrap();
        let ours: std::collections::BTreeSet<usize> =
            kept.captures_iter(include_bytes!("cave.rs")).map(|m| usize::from_str_radix(std::str::from_utf8(&m[1][2..]).unwrap(), 16).unwrap()).collect();
        assert!(ours.contains(&0x1150) && ours.contains(&0x920));
        for o in ours {
            assert!(!slots.iter().any(|s| s + 8 > o && o + 8 > *s), "{o:x} is kept by our code and found")
        }
        if let Some(o) = std::env::var_os("CUTECORD_TEST_OUT") {
            let o = o.into_string().unwrap();
            std::fs::write(&o, &b[..TABLE]).unwrap();
            std::fs::write(
                o + ".txt",
                p.iter().map(|x| format!("{:x} {}\n", x.rva, x.new.iter().map(|b| format!("{b:02x}")).collect::<String>())).collect::<String>(),
            )
            .unwrap();
        }
    }
}
