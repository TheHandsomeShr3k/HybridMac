# SPDX-License-Identifier: GPL-3.0-or-later
# x86-64 density hooks called by the title; globals are the ARM64EC hook state.
.intel_syntax noprefix
.text

.macro density_hook name, original, scale
.p2align 4
.globl \name
.def \name; .scl 2; .type 32; .endef
\name:
    pushfq
    sub rsp, 0x20
    call qword ptr [rip + \original]
    vmulss xmm0, xmm0, dword ptr [rip + \scale]
    add rsp, 0x20
    popfq
    ret
.endm

density_hook winmac_x64_crowd_active_hook, winmac_x64_ORIG_CROWD_ACTIVE, winmac_x64_SCALE_CROWD_ACTIVE
density_hook winmac_x64_crowd_hook, winmac_x64_ORIG_CROWD, winmac_x64_SCALE_CROWD
density_hook winmac_x64_crowd_places_hook, winmac_x64_ORIG_CROWD_PLACES, winmac_x64_SCALE_CROWD
density_hook winmac_x64_traffic_hook, winmac_x64_ORIG_TRAFFIC, winmac_x64_SCALE_TRAFFIC
density_hook winmac_x64_traffic_parked_hook, winmac_x64_ORIG_TRAFFIC_PARKED, winmac_x64_SCALE_TRAFFIC

# Mark the map open, then pass all registers, flags and stack arguments to the original.
.globl winmac_x64_map_frame
.def winmac_x64_map_frame; .scl 2; .type 32; .endef
winmac_x64_map_frame:
    mov byte ptr [rip + winmac_x64_MAP_OPEN], 1
    jmp qword ptr [rip + winmac_x64_MAP_FRAME]
