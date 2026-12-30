# SPDX-License-Identifier: GPL-3.0-or-later
# Assemble for x86_64-pc-windows-msvc so the runtime sees the title's counter and CPU features.
.intel_syntax noprefix
.text

# u64 winmac_x64_rdtsc(void)
.p2align 4
.globl winmac_x64_rdtsc
.def winmac_x64_rdtsc; .scl 2; .type 32; .endef
winmac_x64_rdtsc:
    rdtsc
    shl rdx, 32
    or rax, rdx
    ret

# Win64: ecx = leaf, edx = subleaf, r8 = CpuidResult (crash.rs).
.p2align 4
.globl winmac_x64_cpuid
.def winmac_x64_cpuid; .scl 2; .type 32; .endef
.seh_proc winmac_x64_cpuid
winmac_x64_cpuid:
    push rbx
    .seh_pushreg rbx
    .seh_endprologue
    mov eax, ecx
    mov ecx, edx
    cpuid
    mov [r8], eax
    mov [r8 + 4], ebx
    mov [r8 + 8], ecx
    mov [r8 + 12], edx
    pop rbx
    ret
.seh_endproc
