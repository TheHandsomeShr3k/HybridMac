# float atan2f(float y, float x): xmm0, xmm1 to xmm0. Changes xmm0-xmm5, rax, rcx, rdx, r8-r10.
    movd eax, xmm0
    movd edx, xmm1
    lea r8, [rip + {t}]
    lea ecx, [rax + rax]
    lea r9d, [rdx + rdx]
    mov r10d, 0x40000000
# Both between 2^-63 and 2^64: neither zero, denormal nor without an end.
    sub r9d, r10d
    js 9f
    sub ecx, r10d
    js 5f
# The quotient from 2^-12 to below 2^26, asked before the division: past either end Wine's may not divide, and a division
# would leave its exceptions behind.
    sub ecx, r9d
    add ecx, 0x0c000000
    cmp ecx, 0x26000000
    jae 9f
    movaps xmm2, xmm0
    divss xmm2, xmm1
    shr eax, 31
    shr edx, 31
    andps xmm2, xmmword ptr [r8]
    lea eax, [rax + 2*rdx]
    movd ecx, xmm2
    shl eax, 5
    add rax, r8
    cmp ecx, 0x3ee00000
    jb 4f
# From 7/16 on: the quotient's distance from the nearest of 1/2, 1, 3/2 and infinity, by a second division.
    shr ecx, 18
    mov r9d, 0x1007
    cmp ecx, r9d
    cmova ecx, r9d
    movzx ecx, byte ptr [r8 + rcx + 0x140 - 0xfb8]
    add rcx, r8
    pshufd xmm2, xmm2, 0
    mulps xmm2, xmmword ptr [rcx + 0xc0]
    movsd xmm3, qword ptr [rcx + 0xc8]
    addps xmm2, xmm3
    movshdup xmm3, xmm2
    divss xmm2, xmm3
    movaps xmm3, xmm2
    mulss xmm3, xmm2
    movaps xmm4, xmm3
    mulss xmm4, xmm3
    pshufd xmm4, xmm4, 0
    movaps xmm5, xmmword ptr [r8 + 0x10]
    mulps xmm5, xmm4
    addps xmm5, xmmword ptr [r8 + 0x20]
    mulps xmm5, xmm4
    addss xmm5, dword ptr [r8 + 0x30]
    mulss xmm5, xmm3
    movshdup xmm4, xmm5
    movss xmm0, dword ptr [rcx + 0xd0]
    addss xmm5, xmm4
    mulss xmm5, xmm2
    subss xmm5, dword ptr [rcx + 0xd4]
    subss xmm5, xmm2
    subss xmm0, xmm5
# The half plane: both signs, and pi where x is below zero.
3:  addss xmm0, dword ptr [rax + 0x50]
    xorps xmm0, xmmword ptr [rax + 0x40]
    addss xmm0, dword ptr [rax + 0x54]
    ret
4:  movd r9d, xmm1
    cmp r9d, 0x3f800000
    je 9f
    movaps xmm3, xmm2
    mulss xmm3, xmm2
    movaps xmm4, xmm3
    mulss xmm4, xmm3
    pshufd xmm4, xmm4, 0
    movaps xmm5, xmmword ptr [r8 + 0x10]
    mulps xmm5, xmm4
    addps xmm5, xmmword ptr [r8 + 0x20]
    mulps xmm5, xmm4
    addss xmm5, dword ptr [r8 + 0x30]
    mulss xmm5, xmm3
    movaps xmm0, xmm2
    movshdup xmm4, xmm5
    addss xmm5, xmm4
    mulss xmm5, xmm2
    subss xmm0, xmm5
    jmp 3b
# A zero as y: the result where x is above zero, pi with its sign where x is below.
5:  cmp ecx, 0xc0000000
    jne 9f
    test edx, edx
    js 6f
    ret
6:  xor eax, 0x40490fdb
    movd xmm0, eax
    ret
9:  jmp qword ptr [rip + {host}]
