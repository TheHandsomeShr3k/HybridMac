#!/bin/sh
# What the bridge says about the ray tracing structures that a failed order was building (tools/metal/bridge/ray-builds.h): its own text with
# made-up orders and made-up corners. No GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-ray-builds.XXXXXX")"
trap 'rm -f "$tmp/check.c" "$tmp/check"; rmdir "$tmp"' EXIT

{
    cat <<'C'
#include <assert.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <math.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
typedef unsigned long long u64;
static char said[1 << 16];
static void hf_sag(const char *form, ...)
{
    va_list l;
    va_start(l, form);
    const size_t at = strlen(said);
    vsnprintf(said + at, sizeof said - at, form, l);
    va_end(l);
}
C
    cat "$root/tools/metal/bridge/ray-builds.h"
    cat <<'C'
static float room[40000][9];                            // triangles
static u64 size[200];
static const uint8_t *mesh(int from, int n)             // `n` triangles beside each other, none of them flat
{
    for (int i = from; i < from + n; i++) for (int k = 0; k < 9; k++) room[i][k] = (float)(i - from) + (k == 3 || k == 7) + .5f * (k % 3 == 2);
    return (const uint8_t *)room[from];
}
static void say(int place) { said[0] = 0; sb_say(place, 77, "second"); }
#define SAYS(what) do { if (!strstr(said, what)) { printf("line %d: \"%s\" is missing in\n%s", __LINE__, what, said); exit(1); } } while (0)
#define SAYS_NOT(what) do { if (strstr(said, what)) { printf("line %d: \"%s\" should not be in\n%s", __LINE__, what, said); exit(1); } } while (0)

int main(void)
{
    // An order without such structures says nothing, and neither does a place that is none.
    sb_close(3);
    say(3);
    say(-1);
    say(SB_ORDERS);
    assert(!said[0]);

    // All is well. The second level is refitted, and the third has two geometries of which one is longer than what is read at once.
    sb_level(0); sb_geometry(mesh(0, 12), 12);
    sb_level(1); sb_geometry(mesh(100, 7), 7);
    sb_level(0); sb_geometry(mesh(200, 1), 1); sb_geometry(mesh(300, 1000), 1000);
    sb_size((uint8_t *)&size[0]); sb_size((uint8_t *)&size[1]);
    sb_close(5);
    say(5);
    SAYS("[winmac-hang] order of submission 77 (second queue): it builds 3 bottom levels of ray tracing structures, 1 of them refitted, from 4 geometries with 1020 triangles, the largest level has 1001. As their "
         "corners stand there now: levels on one point 0, triangles with two corners in one place 0, corners that nobody can mean 0, the farthest 1000 out; geometries without a triangle 0. Of the 2 sizes "
         "behind the builds the GPU has written 0\n");
    size[1] = 4096;                                     // read when it is said
    say(5);
    SAYS("Of the 2 sizes behind the builds the GPU has written 1\n");

    // Memory nothing has written: 96 triangles on one point. Beside it a level that only has one flat triangle, one with a geometry that is empty, and one with corners that are none.
    sb_level(0); sb_geometry((const uint8_t *)room[5000], 96);
    sb_level(0); sb_geometry(mesh(5200, 3), 3); memcpy(&room[5201][6], &room[5201][0], 12);
    sb_level(0); sb_geometry(mesh(5300, 2), 2); sb_geometry(NULL, 0); sb_geometry(mesh(5400, 2), 2);
    sb_level(0); sb_geometry(mesh(5500, 9), 9); room[5503][4] = NAN; room[5504][0] = -INFINITY; room[5505][8] = 1e34f; room[5505][7] = 2e5f; room[5506][3] = -2e5f;
    sb_close(6);
    say(6);
    SAYS("it builds 4 bottom levels of ray tracing structures, 0 of them refitted, from 6 geometries with 112 triangles, the largest level has 96.");
    SAYS("levels on one point 1, triangles with two corners in one place 97, corners that nobody can mean 4, the farthest inf out; geometries without a triangle 1. Of the 0 sizes behind the builds the GPU has written 0\n");

    // Two levels, each on a point of its own, are two of them and not one that is not.
    for (int i = 6000; i < 6004; i++) for (int k = 0; k < 9; k++) room[i][k] = i < 6002 ? 7 : 9;
    sb_level(1); sb_geometry((const uint8_t *)room[6000], 2);
    sb_level(1); sb_geometry((const uint8_t *)room[6002], 2);
    sb_close(7);
    say(7);
    SAYS("2 bottom levels of ray tracing structures, 2 of them refitted");
    SAYS("levels on one point 2,");

    // One whose corners all lie on a point that nobody can mean is told as that.
    for (int k = 0; k < 9; k++) room[6100][k] = 2e5f;
    sb_level(0); sb_geometry((const uint8_t *)room[6100], 1);
    sb_close(7);
    say(7);
    SAYS("levels on one point 0, triangles with two corners in one place 1, corners that nobody can mean 3, the farthest 200000 out");

    // The memory may be gone, or was never the bridge's.
    const size_t page = (size_t)getpagesize();
    uint8_t *const gone = mmap(NULL, 4 * page, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0);
    assert(gone != MAP_FAILED);
    sb_level(0); sb_geometry(gone, (uint32_t)(4 * page / 36)); sb_geometry(NULL, 50);
    sb_size(gone); sb_size(NULL);
    sb_close(8);
    munmap(gone, 4 * page);
    say(8);
    SAYS("levels on one point 0,");
    SAYS("Of the 2 sizes behind the builds the GPU has written 0; 1 geometries are not from the copy; 1 could not be read to the end\n");

    // More than there is room for, and the next order begins with an empty list, also behind one that was refused.
    for (int i = 0; i < 600; i++) { sb_level(0); sb_geometry(mesh(i, 1), 1); sb_size((uint8_t *)&size[2]); }
    sb_close(9);
    say(9);
    SAYS("it builds 600 bottom levels");
    SAYS("; only the first 512 of 600 geometries were noted; only the first 128 of 600 sizes were noted\n");
    sb_level(1); sb_geometry(NULL, 5);
    sb_none();
    sb_level(0); sb_geometry(mesh(0, 4), 4);
    sb_close(10);
    say(10);
    SAYS("it builds 1 bottom levels of ray tracing structures, 0 of them refitted, from 1 geometries with 4 triangles");
    SAYS_NOT("noted");
    say(5);                                             // and the older one is still there
    SAYS("from 4 geometries with 1020 triangles");

    // Not without end: an order that failed is one of many when it goes wrong.
    for (int i = 0; i < 100; i++) say(10);
    assert(!said[0]);

    // What it costs a picture: 40 levels with three geometries each in one order of eight.
    const u64 from = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    for (int picture = 0; picture < 5000; picture++)
        for (int k = 0; k < 8; k++) {
            for (int i = 0; i < 40 && !k; i++) { sb_level(i & 1); for (int g = 0; g < 3; g++) sb_geometry((const uint8_t *)room[i], 5); sb_size((uint8_t *)&size[2]); }
            sb_close((picture * 8 + k) % SB_ORDERS);
        }
    const double us = (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - from) / 5e6;
    assert(us < 50);
    printf("ok: %.2f us a picture\n", us);
    return 0;
}
C
} > "$tmp/check.c"

clang -Wall -Wextra -Wno-unused-function -O2 "$tmp/check.c" -o "$tmp/check"
"$tmp/check"
