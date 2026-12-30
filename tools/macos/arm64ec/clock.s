# SPDX-License-Identifier: GPL-3.0-or-later
# QueryPerformanceCounter from the same timestamp counter used by count().
.intel_syntax noprefix
.text
.p2align 4
.globl winmac_x64_QueryPerformanceCounter
.def winmac_x64_QueryPerformanceCounter; .scl 2; .type 32; .endef
winmac_x64_QueryPerformanceCounter:
    rdtsc
    shl rdx, 32
    or rax, rdx
    xor edx, edx
    mov r10d, 100
    div r10
    mov qword ptr [rcx], rax
    mov eax, 1
    ret
