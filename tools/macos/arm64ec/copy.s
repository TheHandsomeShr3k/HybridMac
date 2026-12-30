# SPDX-License-Identifier: GPL-3.0-or-later
.intel_syntax noprefix
.text
.p2align 6
.globl winmac_x64_fast
.def winmac_x64_fast; .scl 2; .type 32; .endef
winmac_x64_fast:
.include "crates/winmac-gpu/src/copy.s"
