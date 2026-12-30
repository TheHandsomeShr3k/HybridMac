# SPDX-License-Identifier: GPL-3.0-or-later
# x86-64 frame-wait entry points; the Rust callbacks preserve the wait semantics.
.intel_syntax noprefix
.text

.globl winmac_x64_Sleep
.def winmac_x64_Sleep; .scl 2; .type 32; .endef
winmac_x64_Sleep:
    mov rdx, [rsp]
    jmp winmac_x64_sleep_from

.globl winmac_x64_WaitForSingleObject
.def winmac_x64_WaitForSingleObject; .scl 2; .type 32; .endef
winmac_x64_WaitForSingleObject:
    mov r8, [rsp]
    jmp winmac_x64_wait_one_from

.globl winmac_x64_WaitForSingleObjectEx
.def winmac_x64_WaitForSingleObjectEx; .scl 2; .type 32; .endef
winmac_x64_WaitForSingleObjectEx:
    mov r9, [rsp]
    jmp winmac_x64_wait_one_ex_from

.globl winmac_x64_WaitForMultipleObjects
.def winmac_x64_WaitForMultipleObjects; .scl 2; .type 32; .endef
winmac_x64_WaitForMultipleObjects:
    sub rsp, 0x38
    mov rax, [rsp + 0x38]
    mov [rsp + 0x20], rax
    call winmac_x64_wait_many_from
    add rsp, 0x38
    ret

.globl winmac_x64_SleepConditionVariableCS
.def winmac_x64_SleepConditionVariableCS; .scl 2; .type 32; .endef
winmac_x64_SleepConditionVariableCS:
    mov r9, [rsp]
    jmp winmac_x64_sleep_condition_from

.globl winmac_x64_EnterCriticalSection
.def winmac_x64_EnterCriticalSection; .scl 2; .type 32; .endef
winmac_x64_EnterCriticalSection:
    mov rdx, [rsp]
    jmp winmac_x64_enter_cs_from

.globl winmac_x64_AcquireSRWLockExclusive
.def winmac_x64_AcquireSRWLockExclusive; .scl 2; .type 32; .endef
winmac_x64_AcquireSRWLockExclusive:
    mov rdx, [rsp]
    jmp winmac_x64_acquire_srw_excl_from

.globl winmac_x64_AcquireSRWLockShared
.def winmac_x64_AcquireSRWLockShared; .scl 2; .type 32; .endef
winmac_x64_AcquireSRWLockShared:
    mov rdx, [rsp]
    jmp winmac_x64_acquire_srw_shrd_from

.globl winmac_x64_SleepConditionVariableSRW
.def winmac_x64_SleepConditionVariableSRW; .scl 2; .type 32; .endef
winmac_x64_SleepConditionVariableSRW:
    sub rsp, 0x38
    mov rax, [rsp + 0x38]
    mov [rsp + 0x20], rax
    call winmac_x64_sleep_cv_srw_from
    add rsp, 0x38
    ret
