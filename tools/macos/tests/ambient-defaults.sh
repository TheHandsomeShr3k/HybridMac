#!/bin/sh
# Inspect the native launcher's lighting switches without starting Wine.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
fixture="$(mktemp -d "${TMPDIR:-/tmp}/winmac-lighting.XXXXXX")"
trap 'rm -rf "$fixture"' EXIT
dir="$fixture/tools/macos"
# This fork ships no replacement shaders. Files without a shader in them take their place, for the names alone: 64 that
# trace (one of them has a part of its own in the hybrid mode) and, further down, the eight compute helpers.
probe=f22a76fcb967ee59
mkdir -p "$dir" "$fixture/shaders/replace/rt"
for name in "$probe" $(awk 'BEGIN { for (i = 1; i < 64; i++) printf "%016x ", i }'); do
    echo stand-in | tee "$fixture/shaders/replace/rt/$name.compute.views" >"$fixture/shaders/replace/rt/$name.compute.hlsl"
done
for name in repro-native play-main-mac rays rays-compute; do
    cp "$root/tools/macos/$name.sh" "$dir/"
done
cat >"$dir/winmac.sh" <<'STUB'
#!/bin/sh
printf '%s/%s/%s/%s/%s\n' "$WINMAC_AMBIENT" "${WINMAC_METAL_AMBIENT_RECIP-unset}" "${WINMAC_METAL_AMBIENT_SHADE-unset}" "${WINMAC_METAL_AMBIENT_LARGE_GROUPS-unset}" "${WINMAC_METAL_AMBIENT_UNROLL-unset}"
STUB
chmod +x "$dir/winmac.sh"

check() {
    expected=$1
    shift
    actual=$(env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin "$@" bash "$dir/repro-native.sh" test.exe)
    if [ "$actual" != "$expected" ]; then
        echo "Expected $expected for $*, got $actual" >&2
        exit 1
    fi
}
check estimate/1/1/1/1
check estimate/1/1/1/0 WINMAC_METAL_AMBIENT_UNROLL=0
check estimate/1/1/0/1 WINMAC_METAL_AMBIENT_LARGE_GROUPS=0
check estimate/0/1/1/1 WINMAC_METAL_AMBIENT_RECIP=0
check estimate/1/0/1/1 WINMAC_METAL_AMBIENT_SHADE=0
check estimate/0/0/1/1 WINMAC_METAL_AMBIENT_RECIP=0 WINMAC_METAL_AMBIENT_SHADE=0
check /unset/unset/unset/unset WINMAC_AMBIENT=
check /unset/unset/unset/unset RAYS=compute
check /unset/unset/unset/unset RAYS=1 WINMAC_SHADER_REPLACE_DIR="$fixture"
cat >"$dir/winmac.sh" <<'STUB'
#!/bin/sh
printf '%s/%s/%s\n' "${WINMAC_BVH_BRANCH-unset}" "${WINMAC_SHADER_REPLACE-unset}" "${WINMAC_METAL_RT-unset}"
STUB
check 3/unset/unset RAYS=compute
pack=34fb51b8a0312e82,2dc364df5d3278b8,940c2635dc1312f4,f0c91b4d2578f5bf,0908c3a85098c08c,a25ed0e3d4d521ba,eae3498e6553afa8,b1317a69b11072be
for hash in $(echo "$pack" | tr ',' ' '); do
    echo stand-in >"$fixture/shaders/replace/$hash.compute.hlsl"
done
check "3/$pack/unset" RAYS=compute
check "2/$pack/unset" RAYS=compute WINMAC_BVH_BRANCH=2
check "4/$pack/unset" RAYS=compute WINMAC_BVH_BRANCH=4
check 3/unset/unset RAYS=compute WINMAC_COMPUTE_PACK=0
check unset/unset/unset
check unset/unset/unset RAYS=0 WINMAC_COMPUTE_PACK=1
check 3/0123456789abcdef/unset RAYS=compute WINMAC_SHADER_REPLACE=0123456789abcdef
check 3/0/unset RAYS=compute WINMAC_SHADER_REPLACE=0
check "3/$pack/unset" RAYS=compute WINMAC_COMPUTE_PACK=1
tracing=$(for source in "$fixture"/shaders/replace/rt/*.compute.views; do
    test -s "$source" && test -s "${source%.views}.hlsl" || exit 1
    name=${source##*/}
    printf '%s\n' "${name%%.*}"
done | sort -u | paste -sd, -)
test "$(echo "$tracing" | tr ',' '\n' | wc -l)" -eq 64
check "unset/$tracing,$pack/only" RAYS=1
check "unset/0123456789abcdef/only" RAYS=1 WINMAC_SHADER_REPLACE=0123456789abcdef
hybrid=$(echo "$tracing" | tr ',' '\n' | grep -vx "$probe" | paste -sd, -)
test "$(echo "$hybrid" | tr ',' '\n' | wc -l)" -eq 63
check "3/$hybrid,$pack/1" RAYS=hybrid
plus=$(echo "$hybrid,$pack" | tr ',' '\n' | sort -u | paste -sd, -)
check "3/$plus/1" RAYS=hybrid RAYS_PLUS=1
check "2/$probe/1" RAYS=hybrid WINMAC_BVH_BRANCH=2 WINMAC_SHADER_REPLACE="$probe"
cat >"$dir/winmac.sh" <<'STUB'
#!/bin/sh
printf '%s/%s/%s/%s/%s\n' "$WINMAC_BVH_BUILDER" "$WINMAC_STRUCTURE_VIEWS" "$WINMAC_RAY_SKIP" "$WINMAC_AMBIENT" "$WINMAC_ALPHA_LIGHT"
STUB
check 1/1/0// RAYS=hybrid
for conflict in WINMAC_METAL_RT=only WINMAC_BVH_BUILDER=0 WINMAC_STRUCTURE_VIEWS=0; do
    if env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin RAYS=hybrid "$conflict" bash "$dir/repro-native.sh" test.exe 2>"$fixture/error"; then
        exit 1
    fi
    grep -q 'requires both BVH builders' "$fixture/error"
done
cat >"$dir/winmac.sh" <<'STUB'
#!/bin/sh
echo "$WINMAC_UPSCALER_MODE"
STUB
check balanced
for rays in 0 compute 1 hybrid; do
    check balanced RAYS="$rays"
    check quality RAYS="$rays" WINMAC_UPSCALER_MODE=quality
    check 62% RAYS="$rays" WINMAC_UPSCALER_MODE=62%
done
echo 'Lighting, render scale defaults and overrides passed'
