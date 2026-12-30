# SPDX-License-Identifier: GPL-3.0-or-later
.intel_syntax noprefix
.text

# Wine must enter x64 code for vectored exception dispatch (see rewrite.rs).
# Use a register jump so Wine cannot follow the wrapper as an import jump.
# RCX still points to the original EXCEPTION_POINTERS. The callback returns its
# disposition directly to the dispatcher using the caller's stack and shadow space.
# Only volatile RAX changes. With no frame or saved registers, leaf unwind applies.
.macro handler entry, callback
    .p2align 4
    .globl \entry
    .def \entry; .scl 2; .type 32; .endef
\entry:
    movabs rax, offset \callback
    jmp rax
.endm

handler winmac_x64_handler_crash,   winmac_x64_handler
handler winmac_x64_handler_sampler, winmac_x64_on_exception
handler winmac_x64_handler_wcdemand, winmac_x64_outside
handler winmac_x64_handler_watch,   winmac_x64_on_write
