# float expf(float x): xmm0 to xmm0. Changes xmm0-xmm3, rax, rcx, r8, r9.
    movd r9d, xmm0
    lea r8, [rip + {t}]
    lea eax, [r9 + r9]
    cmp eax, 0x85600000
    jae 9f
    cvtss2sd xmm0, xmm0
    movsd xmm2, qword ptr [r8 + 0x108]
    mulsd xmm0, qword ptr [r8 + 0x150]
    movapd xmm1, xmm2
    addsd xmm1, xmm0
    movq rax, xmm1
    subsd xmm1, xmm2
    subsd xmm0, xmm1
# What is left lies within a half of zero: then the whole number is the nearest, in every rounding mode, and Wine's
# `round` gives the same one. On the half itself, or in another mode, Wine's function answers.
    movq rcx, xmm0
    add rcx, rcx
    cmp rcx, qword ptr [r8 + 0x158]
    jae 8f
    mov ecx, eax
    and ecx, 31
    shl rax, 47
    add rax, qword ptr [r8 + 8*rcx]
    movq xmm3, rax
    movddup xmm1, xmm0
    mulsd xmm0, xmm0
    mulpd xmm1, xmmword ptr [r8 + 0x130]
    addpd xmm1, xmmword ptr [r8 + 0x140]
    movhlps xmm2, xmm1
    mulsd xmm0, xmm1
    addsd xmm0, xmm2
    mulsd xmm0, xmm3
    cvtsd2ss xmm0, xmm0
    ret
8:  movd xmm0, r9d
9:  jmp qword ptr [rip + {host}]
