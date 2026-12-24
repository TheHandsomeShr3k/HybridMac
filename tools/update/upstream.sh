#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# For developers: would the newest version of the original WinMac merge into this one? The trial happens in a scratch
# copy outside this repo. It lists the conflicts and says whether the shader store would get a new key.
#   tools/update/upstream.sh check [TAG]
set -eu
case "${1:-}" in
    check|pruefen) shift ;;
    *) echo "usage: $0 check [TAG]" >&2; exit 2 ;;
esac
exec /usr/bin/python3 -I -B "$(dirname "$0")/update.py" upstream-check "$@"
