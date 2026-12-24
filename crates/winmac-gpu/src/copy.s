# rcx: to, rdx: from, r8: bytes; rax: to. Overlap allowed. Only xmm0-xmm5 and rax, rcx, rdx, r8-r11 change; no stack.
    mov rax, rcx
2:  cmp r8, 16
    jb 4f
    cmp r8, 32
    ja 5f
    movups xmm0, [rdx]
    movups xmm1, [rdx + r8 - 16]
    movups [rcx], xmm0
    movups [rcx + r8 - 16], xmm1
    ret
# Under 16: 8 and more, 4 and more, 1 to 3, none.
4:  cmp r8d, 8
    jb 3f
    mov r9, [rdx]
    mov r10, [rdx + r8 - 8]
    mov [rcx], r9
    mov [rcx + r8 - 8], r10
    ret
3:  cmp r8d, 4
    jb 3f
    mov r9d, [rdx]
    mov r10d, [rdx + r8 - 4]
    mov [rcx], r9d
    mov [rcx + r8 - 4], r10d
    ret
3:  test r8d, r8d
    je 3f
    mov r11d, r8d
    shr r11d, 1
    movzx r9d, byte ptr [rdx]
    movzx r10d, byte ptr [rdx + r8 - 1]
    movzx edx, byte ptr [rdx + r11]
    mov [rcx], r9b
    mov [rcx + r11], dl
    mov [rcx + r8 - 1], r10b
3:  ret
# 33 to 64.
5:  cmp r8, 64
    ja 6f
    movups xmm0, [rdx]
    movups xmm1, [rdx + 16]
    movups xmm2, [rdx + r8 - 32]
    movups xmm3, [rdx + r8 - 16]
    movups [rcx], xmm0
    movups [rcx + 16], xmm1
    movups [rcx + r8 - 32], xmm2
    movups [rcx + r8 - 16], xmm3
    ret
# 65 to 96.
6:  cmp r8, 96
    ja 7f
    movups xmm0, [rdx]
    movups xmm1, [rdx + 16]
    movups xmm2, [rdx + 32]
    movups xmm3, [rdx + r8 - 48]
    movups xmm4, [rdx + r8 - 32]
    movups xmm5, [rdx + r8 - 16]
    movups [rcx], xmm0
    movups [rcx + 16], xmm1
    movups [rcx + 32], xmm2
    movups [rcx + r8 - 48], xmm3
    movups [rcx + r8 - 32], xmm4
    movups [rcx + r8 - 16], xmm5
    ret
# More: 64 at a time, from the end where the target begins inside the source; the last 1 to 64 as above (each byte is
# read before anything is written over it).
7:  mov r9, rcx
    sub r9, rdx
    cmp r9, r8
    jb 9f
    cmp r8, 256
    jae 7f
8:  movups xmm0, [rdx]
    movups xmm1, [rdx + 16]
    movups xmm2, [rdx + 32]
    movups xmm3, [rdx + 48]
    add rdx, 64
    movups [rcx], xmm0
    movups [rcx + 16], xmm1
    movups [rcx + 32], xmm2
    movups [rcx + 48], xmm3
    add rcx, 64
    sub r8, 64
    cmp r8, 64
    ja 8b
    jmp 2b
9:  movups xmm0, [rdx + r8 - 64]
    movups xmm1, [rdx + r8 - 48]
    movups xmm2, [rdx + r8 - 32]
    movups xmm3, [rdx + r8 - 16]
    movups [rcx + r8 - 64], xmm0
    movups [rcx + r8 - 48], xmm1
    movups [rcx + r8 - 32], xmm2
    movups [rcx + r8 - 16], xmm3
    sub r8, 64
    cmp r8, 64
    ja 9b
    jmp 2b
# 256 and more, forward: the target's 16 byte lines whole (a store across two of them costs twice). 64 bytes are always
# read ahead of what is written, and the last 64 come from the end.
7:  lea r10, [rdx + r8]
    lea r11, [rcx + r8]
    movups xmm5, [rdx]
    mov r9d, ecx
    and r9d, 15
    sub rcx, r9
    sub rdx, r9
    movups xmm0, [rdx + 16]
    movups xmm1, [rdx + 32]
    movups xmm2, [rdx + 48]
    movups xmm3, [rdx + 64]
    movups [rax], xmm5
    lea r8, [r8 + r9 - 144]
6:  movaps [rcx + 16], xmm0
    movups xmm0, [rdx + 80]
    movaps [rcx + 32], xmm1
    movups xmm1, [rdx + 96]
    movaps [rcx + 48], xmm2
    movups xmm2, [rdx + 112]
    movaps [rcx + 64], xmm3
    movups xmm3, [rdx + 128]
    add rcx, 64
    add rdx, 64
    sub r8, 64
    ja 6b
    movups xmm4, [r10 - 64]
    movaps [rcx + 16], xmm0
    movups xmm0, [r10 - 48]
    movaps [rcx + 32], xmm1
    movups xmm1, [r10 - 32]
    movaps [rcx + 48], xmm2
    movups xmm2, [r10 - 16]
    movaps [rcx + 64], xmm3
    movups [r11 - 64], xmm4
    movups [r11 - 48], xmm0
    movups [r11 - 32], xmm1
    movups [r11 - 16], xmm2
    ret
