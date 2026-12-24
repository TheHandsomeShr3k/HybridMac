# float exp2f(float x): xmm0 to xmm0. Changes xmm0-xmm3, rax, rcx, r8.
    movd eax, xmm0
    lea r8, [rip + {t}]
    add eax, eax
    cmp eax, 0x86000000
    jae 9f
    cvtss2sd xmm0, xmm0
    movsd xmm2, qword ptr [r8 + 0x100]
    movapd xmm1, xmm2
    addsd xmm1, xmm0
    movq rax, xmm1
    subsd xmm1, xmm2
    mov ecx, eax
    and ecx, 31
    shl rax, 47
    add rax, qword ptr [r8 + 8*rcx]
    subsd xmm0, xmm1
    movq xmm3, rax
    movddup xmm1, xmm0
    mulsd xmm0, xmm0
    mulpd xmm1, xmmword ptr [r8 + 0x110]
    addpd xmm1, xmmword ptr [r8 + 0x120]
    movhlps xmm2, xmm1
    mulsd xmm0, xmm1
    addsd xmm0, xmm2
    mulsd xmm0, xmm3
    cvtsd2ss xmm0, xmm0
    ret
9:  jmp qword ptr [rip + {host}]
