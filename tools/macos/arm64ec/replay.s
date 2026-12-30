# SPDX-License-Identifier: GPL-3.0-or-later
# Replay thunk; callbacks and TLS settings are ARM64EC Rust data/functions.
.intel_syntax noprefix
.text

.extern winmac_x64_TLS_SLOT
.extern winmac_x64_FLAG_AT
.extern winmac_x64_begin
.extern winmac_x64_pass
.extern winmac_x64_restore
.extern winmac_x64_end

.globl winmac_replay_thunk
.def winmac_replay_thunk; .scl 2; .type 32; .endef
.seh_proc winmac_replay_thunk
winmac_replay_thunk:
    mov rax, gs:[0x58]
    add rax, [rip + winmac_x64_TLS_SLOT]
    mov rax, [rax]
    add rax, [rip + winmac_x64_FLAG_AT]
    cmp byte ptr [rax], 0
    je 2f
    jmp qword ptr [r11]
2:
    push rbp
    .seh_pushreg rbp
    mov rbp, rsp
    .seh_setframe rbp, 0
    push rbx
    .seh_pushreg rbx
    push rsi
    .seh_pushreg rsi
    push rdi
    .seh_pushreg rdi
    push r12
    .seh_pushreg r12
    sub rsp, 0x100
    .seh_stackalloc 0x100
    .seh_endprologue
    mov [rsp + 0x80], rcx
    mov [rsp + 0x88], rdx
    mov [rsp + 0x90], r8
    mov [rsp + 0x98], r9
    mov [rsp + 0xA0], r10
    movaps [rsp + 0xB0], xmm0
    movaps [rsp + 0xC0], xmm1
    movaps [rsp + 0xD0], xmm2
    movaps [rsp + 0xE0], xmm3
    mov rbx, r11
    mov rcx, rbx
    call winmac_x64_begin
    mov r12d, eax
3:
    test r12d, r12d
    jz 4f
    mov rcx, rbx
    mov edx, r12d
    call winmac_x64_pass
    lea rsi, [rbp + 0x30]
    lea rdi, [rsp + 0x20]
    mov ecx, 8
    rep movsq
    mov rcx, [rsp + 0x80]
    mov rdx, [rsp + 0x88]
    mov r8, [rsp + 0x90]
    mov r9, [rsp + 0x98]
    mov r10, [rsp + 0xA0]
    movaps xmm0, [rsp + 0xB0]
    movaps xmm1, [rsp + 0xC0]
    movaps xmm2, [rsp + 0xD0]
    movaps xmm3, [rsp + 0xE0]
    call qword ptr [rbx]
    dec r12d
    jmp 3b
4:
    mov rcx, rbx
    call winmac_x64_restore
    lea rsi, [rbp + 0x30]
    lea rdi, [rsp + 0x20]
    mov ecx, 8
    rep movsq
    mov rcx, [rsp + 0x80]
    mov rdx, [rsp + 0x88]
    mov r8, [rsp + 0x90]
    mov r9, [rsp + 0x98]
    mov r10, [rsp + 0xA0]
    movaps xmm0, [rsp + 0xB0]
    movaps xmm1, [rsp + 0xC0]
    movaps xmm2, [rsp + 0xD0]
    movaps xmm3, [rsp + 0xE0]
    call qword ptr [rbx]
    mov [rsp + 0xA8], rax
    movaps [rsp + 0xF0], xmm0
    mov rcx, rbx
    call winmac_x64_end
    mov rax, [rsp + 0xA8]
    movaps xmm0, [rsp + 0xF0]
    add rsp, 0x100
    pop r12
    pop rdi
    pop rsi
    pop rbx
    pop rbp
    ret
.seh_endproc
