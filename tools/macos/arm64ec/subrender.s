# SPDX-License-Identifier: GPL-3.0-or-later
# x86-64 subrender routines; callbacks are ARM64EC Rust functions.
.intel_syntax noprefix
# Direct64: 64 cache buckets, each on its own 128-byte line.
.bss
.p2align 7
winmac_track_cache_buckets:
    .zero 64 * 128
.text

.globl winmac_track_cell
.def winmac_track_cell; .scl 2; .type 32; .endef
winmac_track_cell:
    pushfq
    cmp byte ptr [rip + winmac_track_x64_mode], 0
    je .Ltrack_forward

    push rcx
    push rdx
    mov rdx, [rsp + 48]                 # entry (stack: flags, two saves, return, kind, slot, entry)
    mov rax, rdx
    shr rax, 8
    xor rax, rdx
    # Use the hash starting at bit 4, adding bits only as capacity grows.
    # Place the index directly at the set's byte-offset bits.
    shl rax, 3
    and eax, 63 * 128
    lea rcx, [rip + winmac_track_cache_buckets]
    add rcx, rax
    # Retain the bucket address in RCX across a miss.
    mov rax, [rcx]                      # aligned AMD64 acquire load; only this snapshot is used
    test rax, rax
    jz .Ltrack_fill
    cmp [rax + 48], rdx
    jne .Ltrack_fill
    mov rdx, [rsp + 40]
    sub rdx, 5
    jb .Ltrack_invalid                  # Rust owns overflow handling in checked builds
    add rdx, rdx
    jc .Ltrack_invalid
    add rdx, [rsp + 32]
    jc .Ltrack_invalid
    cmp rdx, 5
    jbe .Ltrack_index
    mov edx, 5
.Ltrack_index:
    lea rax, [rax + rdx*8]
    pop rdx
    pop rcx
    popfq
    ret

.Ltrack_invalid:
    xor ecx, ecx
.Ltrack_fill:
    # Save the bucket on the stack across the callback. RAX is the only
    # register whose incoming value the private ABI permits us to discard.
    mov rax, rcx
    pop rdx
    pop rcx
    push rax
    jmp .Ltrack_frame
.Ltrack_forward:
    push 0                              # no publication on the disabled path
.Ltrack_frame:
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 48]
    mov rdx, [rbp + 40]
    mov r8, [rbp + 32]
    call winmac_x64_track_cell
    mov rcx, [rbp + 8]
    test rcx, rcx
    jz .Ltrack_restore
    mov rdx, rax
    and rdx, -128                       # TrackCells base for any of the six returned cells
    mov [rcx], rdx                      # aligned AMD64 release store; concurrent replacement is safe
.Ltrack_restore:
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    lea rsp, [rsp + 8]
    popfq
    ret


.globl winmac_shadow_view
.def winmac_shadow_view; .scl 2; .type 32; .endef
winmac_shadow_view:
    pushfq
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 40]
    mov rdx, [rbp + 32]
    mov r8, [rbp + 24]
    call winmac_x64_shadow_view
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    popfq
    ret

.globl winmac_shadow_view_r12
.def winmac_shadow_view_r12; .scl 2; .type 32; .endef
winmac_shadow_view_r12:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r12, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call winmac_shadow_view
    lea rsp, [rsp + 24]
    mov r12, rax
    popfq
    ret

.globl winmac_shadow_view_r15
.def winmac_shadow_view_r15; .scl 2; .type 32; .endef
winmac_shadow_view_r15:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r15, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call winmac_shadow_view
    lea rsp, [rsp + 24]
    mov r15, rax
    popfq
    ret

.globl winmac_track_load_first
.def winmac_track_load_first; .scl 2; .type 32; .endef
winmac_track_load_first:
    cmp edi, 5
    jae 1f
    mov r12, [r13 + rdi*8]
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call winmac_track_cell
    lea rsp, [rsp + 24]
    mov r12, [rax]
    pop rax
    ret

.globl winmac_track_store_first
.def winmac_track_store_first; .scl 2; .type 32; .endef
winmac_track_store_first:
    cmp edi, 5
    jae 1f
    mov [r13 + rdi*8], r12
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call winmac_track_cell
    lea rsp, [rsp + 24]
    mov [rax], r12
    pop rax
    ret

.globl winmac_track_clear_second
.def winmac_track_clear_second; .scl 2; .type 32; .endef
winmac_track_clear_second:
    pushfq
    cmp edi, 5
    jae 1f
    mov qword ptr [r13 + rdi*8 + 0x28], 0
    popfq
    ret
1:  push rax
    push r13
    push rdi
    push 1
    call winmac_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret

.globl winmac_track_load_second
.def winmac_track_load_second; .scl 2; .type 32; .endef
winmac_track_load_second:
    cmp r12d, 5
    jae 1f
    mov rbx, [r14 + r12*8 + 0x28]
    ret
1:  push rax
    push r14
    push r12
    push 1
    call winmac_track_cell
    lea rsp, [rsp + 24]
    mov rbx, [rax]
    pop rax
    ret

.globl winmac_track_store_second
.def winmac_track_store_second; .scl 2; .type 32; .endef
winmac_track_store_second:
    cmp r12d, 5
    jae 1f
    mov [r14 + r12*8 + 0x28], rbx
    ret
1:  push rax
    push r14
    push r12
    push 1
    call winmac_track_cell
    lea rsp, [rsp + 24]
    mov [rax], rbx
    pop rax
    ret

.globl winmac_track_clear_first
.def winmac_track_clear_first; .scl 2; .type 32; .endef
winmac_track_clear_first:
    pushfq
    cmp r12d, 5
    jae 1f
    mov qword ptr [r14 + r12*8], 0
    popfq
    ret
1:  push rax
    push r14
    push r12
    push 0
    call winmac_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret
