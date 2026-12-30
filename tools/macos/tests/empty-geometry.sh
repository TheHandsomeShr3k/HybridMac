#!/bin/sh
# Metal asks that the corners of every geometry of a ray tracing structure have an address, also of one with no triangle (MTL4AccelerationStructure.h: "the
# buffer address for the buffer range is not zero"). What the bridge describes such a geometry with, from its own text and with made-up buffers. No GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-empty-geometry.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT
[ "$(sw_vers -productVersion | cut -d. -f1)" -ge 26 ] || { echo "skipped: Metal 4 begins with macOS 26"; exit 0; }

{
    cat <<'C'
#import <Metal/Metal.h>
#include <assert.h>
#include <stdatomic.h>
typedef unsigned long long u64;
#define OBJ(h) ((__bridge id)(void *)(uintptr_t)(h))
// As much of a buffer as the description asks for. It is no buffer of a GPU.
@interface Made : NSObject
@property u64 gpuAddress;
@property NSUInteger length;
@end
@implementation Made
@end
static Made *made(u64 at, NSUInteger length) { Made *m = [Made new]; m.gpuAddress = at; m.length = length; return m; }
static u64 name(Made *m) { return (u64)(uintptr_t)(__bridge void *)m; }
C
    grep '^#define RT_GEOMETRY_WORDS ' "$bridge"
    grep '^static _Atomic u64 rt_emptied;' "$bridge"
    sed -n '/^static MTL4PrimitiveAccelerationStructureDescriptor \*rt_bottom_m4(/,/^}/p' "$bridge"
    # The words of a geometry as they are taken over when its corners come from the copy (q: where they lie in it).
    echo 'static void from_the_copy(const u64 *g, const u64 *q, u64 *z) {'
    sed -n '/^        const u64 neu\[RT_GEOMETRY_WORDS\] = {/p; /^        memcpy(z, neu, sizeof neu);/p' "$bridge"
    cat <<'C'
}
static MTL4AccelerationStructureTriangleGeometryDescriptor *part(MTL4PrimitiveAccelerationStructureDescriptor *d, int i) { return (id)d.geometryDescriptors[(NSUInteger)i]; }

int main(void)
{
    @autoreleasepool {
        Made *const corners = made(0x8000000, 4096), *const zeros = made(0x9000000, 65536), *const copy = made(0xa000000, 1 << 20), *const lost = made(0xb000000, 1 << 20);
        // As the Rust side names them: 10 triangles, none (a small buffer of zeros), 5 triangles.
        const u64 given[3][RT_GEOMETRY_WORDS] = { { name(corners), 0, 12, 30, 0, 0, 0, 10, 1, 0, 0, 360, 0 }, { name(zeros), 0, 12, 30, 0, 0, 0, 0, 1, 0, 0, 0, 0 }, { name(corners), 360, 12, 30, 0, 0, 0, 5, 1, 0, 0, 180, 0 } };
        const u64 q[2][4] = { { name(copy), 1024, 20, 0 }, { name(copy), 1024, 20, 10 } };
        u64 words[3][RT_GEOMETRY_WORDS];
        from_the_copy(given[0], q[0], words[0]);
        from_the_copy(given[1], NULL, words[1]);
        from_the_copy(given[2], q[1], words[2]);

        for (int reuse = 0; reuse < 2; reuse++)
            for (int way = 0; way < 2; way++) {
                MTL4PrimitiveAccelerationStructureDescriptor *const d = rt_bottom_m4(way ? words[0] : given[0], 3, 1, 0, reuse);
                assert(d.geometryDescriptors.count == 3);
                assert(part(d, 0).triangleCount == 10 && part(d, 1).triangleCount == 0 && part(d, 2).triangleCount == 5);
                for (int i = 0; i < 3; i++)
                    if (!part(d, i).vertexBuffer.bufferAddress) { printf("geometry %d of 3 with %lu triangles, %s: its corners have the address 0\n", i + 1, (unsigned long)part(d, i).triangleCount, way ? "from the copy" : "from the title's memory"); return 1; }
                // The ones with triangles are what they were.
                assert(part(d, 0).vertexBuffer.bufferAddress == (way ? 0xa000000ull + 1044 : 0x8000000ull) && part(d, 0).vertexBuffer.length == 360);
                assert(part(d, 2).vertexBuffer.bufferAddress == (way ? 0xa000000ull + 1044 + 360 : 0x8000000ull + 360) && part(d, 2).vertexBuffer.length == 180);
                assert(part(d, 1).vertexBuffer.bufferAddress == 0x9000000ull && part(d, 1).vertexStride == 12);
            }
        // Alone in its structure, where one description is used again and again, and behind a full one.
        assert(part(rt_bottom_m4(given[0], 1, 1, 0, 1), 0).triangleCount == 10);
        const MTL4AccelerationStructureTriangleGeometryDescriptor *const alone = part(rt_bottom_m4(given[1], 1, 1, 0, 1), 0);
        assert(alone.triangleCount == 0 && alone.vertexBuffer.bufferAddress == 0x9000000ull);
        // Two that the bridge empties itself: their memory is gone, or too short, the second with its place behind the end.
        const u64 emptied[2][RT_GEOMETRY_WORDS] = { { name(lost), 64, 12, 30, 0, 0, 0, 4, 1, 0, 0, 144, 0 }, { name(corners), 8192, 12, 30, 0, 0, 0, 4, 1, 0, 0, 144, 0 } };
        freopen("/dev/null", "w", stderr);              // it says so there
        MTL4PrimitiveAccelerationStructureDescriptor *const e = rt_bottom_m4(emptied[0], 2, 1, name(lost), 0);
        for (int i = 0; i < 2; i++) assert(part(e, i).triangleCount == 0 && part(e, i).vertexBuffer.bufferAddress != 0);
        printf("ok\n");
    }
    return 0;
}
C
} > "$tmp/check.m"

clang -fobjc-arc -Wall -Wno-unused-function -Wno-unguarded-availability-new -O1 -framework Foundation -framework Metal "$tmp/check.m" -o "$tmp/check"
"$tmp/check"
