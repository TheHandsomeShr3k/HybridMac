# The title traces rays with its own programs. Its BVH builder
# runs on the Mac and the title's ray programs walk its structures as translated compute. No Metal ray queries, and
# the ray traversal remains in compute. Not run by itself: play-main-mac.sh reads it in
# rays.sh's place with RAYS=compute, on the native Metal backend (WINMAC_GPU=metal, as repro-native.sh and
# play-logged.sh start it):
#   RAYS=compute tools/macos/repro-native.sh <the title's executable>
# It uses play-main-mac.sh's d(): any switch set before the launcher wins. WINMAC_COMPUTE_PACK=0 disables eight
# non-tracing helpers (compute replacements), which are used only from a folder of your own. An explicit WINMAC_SHADER_REPLACE list wins.
#  - WINMAC_BVH_BUILDER=1: the title's structure builder runs its own programs (crates/winmac-gpu/src/pipeline/builder.rs).
#  - WINMAC_STRUCTURE_VIEWS=1: a structure's view gives the walking programs the structure's address; without it every
#    ray misses.
#  - WINMAC_BVH_BRANCH=3: reuse direction signs and simplify parallel ray tests.
#  - WINMAC_RAY_SKIP=0, and the two stand-ins for rays that never hit (WINMAC_AMBIENT, WINMAC_ALPHA_LIGHT) empty, as
#    in rays.sh: the ray passes run and their light is the title's.
# The title keeps its own quality settings and output size (its saved settings); the F10 menu stays, as it holds
# WinMac's own options only.
d WINMAC_BVH_BUILDER 1
d WINMAC_STRUCTURE_VIEWS 1
d WINMAC_BVH_BRANCH 3
d WINMAC_RAY_SKIP 0
d WINMAC_AMBIENT ''
d WINMAC_ALPHA_LIGHT ''
if [ -n "${WINMAC_METAL_RT:-}" ]; then
  echo "rays-compute.sh: unset WINMAC_METAL_RT to run compute rays alone" >&2
fi
# This fork ships no replacements: the eight are named only where a folder of your own has them.
if [ "${WINMAC_COMPUTE_PACK:-1}" = 1 ] &&
   { [ -n "${WINMAC_SHADER_REPLACE_DIR:-}" ] || [ -f "$(dirname "$0")/../../shaders/replace/34fb51b8a0312e82.compute.hlsl" ]; }; then
  d WINMAC_SHADER_REPLACE 34fb51b8a0312e82,2dc364df5d3278b8,940c2635dc1312f4,f0c91b4d2578f5bf,0908c3a85098c08c,a25ed0e3d4d521ba,eae3498e6553afa8,b1317a69b11072be
elif [ -n "${WINMAC_SHADER_REPLACE:-}" ]; then
  echo "rays-compute.sh: using the explicit WINMAC_SHADER_REPLACE setting" >&2
fi
