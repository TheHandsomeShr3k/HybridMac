#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# made-picture.sh with WINMAC_FG_LATE=1: the window is asked for a picture only when there is one to show (tools/metal/bridge/fg-late.h). Whatever holds there for made pictures and the title's own holds here
# as well; and at 3840x2160, where both networks take 20 ms of the 33 that a picture takes, the Neural Engine makes them all, in time and evenly.
exec env WINMAC_FG_LATE=1 "$(dirname "$0")/made-picture.sh"
