//! `src/inside.rs` as a program of its own: no runtime, no imports, so it can be put into Discord as it is.
#![no_std]
#[path = "../src/inside.rs"]
mod inside;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { core::arch::asm!("ud2", options(noreturn)) }
}

core::arch::global_asm!(
    r#"
.globl memcpy
.globl memmove
.globl memset
.globl memcmp
.p2align 4
memcpy:
    mov rax, rcx
    mov r10, rsi
    mov r11, rdi
    mov rdi, rcx
    mov rsi, rdx
    mov rcx, r8
    rep movsb
    mov rsi, r10
    mov rdi, r11
    ret
.p2align 4
memmove:
    mov rax, rcx
    sub rax, rdx
    cmp rax, r8
    mov rax, rcx
    jae memcpy
2:  test r8, r8
    je 3f
    dec r8
    mov r9b, [rdx+r8]
    mov [rcx+r8], r9b
    jmp 2b
3:  ret
.p2align 4
memset:
    mov r11, rdi
    mov r9, rcx
    mov rdi, rcx
    mov eax, edx
    mov rcx, r8
    rep stosb
    mov rdi, r11
    mov rax, r9
    ret
.p2align 4
memcmp:
    xor r9d, r9d
2:  cmp r9, r8
    je 3f
    movzx eax, byte ptr [rcx+r9]
    movzx r10d, byte ptr [rdx+r9]
    inc r9
    sub eax, r10d
    je 2b
    ret
3:  xor eax, eax
    ret
"#
);
