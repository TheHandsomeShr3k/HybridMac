# float sinf(float x): xmm0 to xmm0. Changes xmm0-xmm4, rax, rcx, rdx, r8, r9.
    movd r9d, xmm0
    lea r8, [rip + {t} + 40]
    lea ecx, [r9 + r9]
    cmp ecx, 0x81c463aa
    ja 9f
    cvtss2sd xmm0, xmm0
    movapd xmm1, xmm0
    mulsd xmm0, qword ptr [r8 + 0x30]
    addsd xmm0, qword ptr [r8 + 0x58]
    movq rax, xmm0
    movsxd rdx, eax
    subsd xmm1, qword ptr [r8 + 8*rdx]
# The rest without its sign: from the limit of Wine's short series to a quarter of pi. That also says the quadrant is the
# nearest one, in every rounding mode.
    movq rdx, xmm1
    add rdx, rdx
    sub rdx, qword ptr [r8 + 0x90]
    cmp rdx, qword ptr [r8 + 0x98]
    jae 5f
    test al, 1
    jne 7f
    shl rax, 62
    movapd xmm2, xmm1
    movq xmm0, rax
    mulsd xmm2, xmm1
    xorpd xmm1, xmm0
    movddup xmm3, xmm2
    movapd xmm4, xmm2
    mulpd xmm3, xmmword ptr [r8 + 0x38]
    mulsd xmm4, xmm1
    mulsd xmm2, xmm2
    addpd xmm3, xmmword ptr [r8 + 0x48]
    mulsd xmm2, xmm4
    mulsd xmm4, xmm3
    movhlps xmm3, xmm3
    addsd xmm1, xmm4
    mulsd xmm2, xmm3
    addsd xmm1, xmm2
    cvtsd2ss xmm0, xmm1
    ret
7:  mulsd xmm1, xmm1
    movsd xmm0, qword ptr [r8 + 0x60]
    and eax, 2
    mulsd xmm0, xmm1
    shl eax, 30
    addsd xmm0, qword ptr [r8 + 0x68]
    mulsd xmm0, xmm1
    addsd xmm0, qword ptr [r8 + 0x70]
    mulsd xmm0, xmm1
    addsd xmm0, qword ptr [r8 + 0x78]
    mulsd xmm0, xmm1
    addsd xmm0, qword ptr [r8 + 0x80]
    mulsd xmm0, xmm1
    movd xmm2, eax
    addsd xmm0, qword ptr [r8 + 0x88]
    cvtsd2ss xmm0, xmm0
    xorps xmm0, xmm2
    ret
# Small angles: a zero, or Wine's short series where it takes it; the rest is Wine's.
5:  cmp ecx, 0x78000000
    jae 8f
    test ecx, ecx
    je 6f
    cmp ecx, 0x73000000
    jb 8f
# In another rounding mode the quadrant found for so small an angle may be the next one: from the angle again.
    movd xmm1, r9d
    cvtss2sd xmm1, xmm1
    movapd xmm0, xmm1
    mulsd xmm0, xmm1
    mulsd xmm0, qword ptr [r8 + 0x48]
    addsd xmm0, qword ptr [r8 + 0x88]
    mulsd xmm0, xmm1
    cvtsd2ss xmm0, xmm0
    ret
6:  movd xmm0, r9d
    ret
8:  movd xmm0, r9d
9:  jmp qword ptr [rip + {host}]
