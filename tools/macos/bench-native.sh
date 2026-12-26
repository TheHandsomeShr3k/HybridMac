#!/bin/bash
# One timed run of tools/macos/repro-native.sh for comparing settings: it starts the game, lets it run DURATION seconds
# (the first screens are passed by the key presses play-main-mac.sh sends), stops only the processes it started, and
# prints the score of the run's 5 s windows.
#   tools/macos/bench-native.sh <game executable> <tag> [seconds=300] [WINMAC_X=value ...]
# The log goes to <tag>.log in the checkout's git-ignored bench-logs folder. Build winmac.exe first (cargo build --release -p winmac --target
# x86_64-pc-windows-gnullvm) or the build time eats the run. Noise between two identical runs is about +-1.5 fps:
# compare variants only in interleaved pairs (A, B, A, B, ...) with 25 s between runs.
set -u
exe="${1:?game executable}"; tag="${2:?tag}"; dur="${3:-300}"; shift 3 2>/dev/null || shift $#
for kv in "$@"; do export "$kv"; done
REPO="$(cd "$(dirname "$0")/../.." && pwd)"
mem=$(ioreg -r -d 1 -c AGXAccelerator -w0 | grep -o '"In use system memory"=[0-9]*' | cut -d= -f2)
[ "${mem:-0}" -lt 3000000000 ] || { echo "the GPU still holds $((mem / 1048576)) MiB from an earlier run; wait or reboot" >&2; exit 1; }
mkdir -p "$REPO/bench-logs"; log="$REPO/bench-logs/$tag.log"
memory="$REPO/bench-logs/$tag-memwatch.csv"
kids() { for c in $(pgrep -P "$1"); do kids "$c"; echo "$c"; done; }
cleaned=0
cleanup() {
  [ "$cleaned" -eq 0 ] || return
  cleaned=1
  trap '' INT TERM
  if [ -n "${top:-}" ]; then
    for p in $(kids "$top" 2>/dev/null); do kill "$p" 2>/dev/null || true; done
    kill "$top" 2>/dev/null || true
  fi
  if [ -n "${mempid:-}" ]; then
    kill "$mempid" 2>/dev/null || true
  fi
  trap 'exit 130' INT
  trap 'exit 143' TERM
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"$REPO/tools/macos/repro-native.sh" "$exe" > "$log" 2>&1 &
top=$!
"$REPO/tools/macos/memwatch.sh" "$memory" >/dev/null 2>&1 &
mempid=$!
sleep "$dur"
cleanup
sleep 5
"$REPO/tools/macos/score-bench.sh" "$log"
