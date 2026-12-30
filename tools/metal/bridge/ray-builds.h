// ray-builds.h: what ray tracing structures were built from in an order that the GPU never got done with. Included by metal-bridge.sh behind group-counts.h.
//
// An order for the second queue holds nothing but commands of Metal's own: bottom levels that are built or refitted, the sizes they come to, and copies of those. On an M3 Pro the GPU stood in one of them for
// 12 s, busy all the time, and nothing in the log says what it could not get over. But what Metal was given can be looked at afterwards: the corners of the triangles lie in the bridge's own copy, in memory that
// the processor sees, and nothing writes there while the order is open.
//
// So every order keeps a list of the places. When it is lost or does not come back, one line with [winmac-hang] says how many levels it had and how many of them were refitted, whether all triangles of a level lie
// on one point, whether a geometry has none, and how far out the corners are. Behind the builds the GPU writes a size for each level that the title asked about, to a place that was 0 before: with none of
// them there it stood in the builds, with all of them it was through with those.
// Always on: a geometry costs a few stores, an order one copy of its list, and nothing that the GPU does is changed.
enum { SB_PARTS = 512, SB_SIZES = 128, SB_ORDERS = 64, SB_SAID = 24, SB_LOOK = 2000000 };
struct sb_part { const uint8_t *corners; uint32_t triangles, level; };              // nine floats a triangle (NULL: not from the copy); which level of the order it belongs to, from 1 on
struct sb_list { uint32_t levels, refits, n, all, sizes, asked; struct sb_part part[SB_PARTS]; const uint8_t *size[SB_SIZES]; };
static struct sb_list sb_open, sb_orders[SB_ORDERS];                                // the order that is being made (submit_lock held), and the last ones by their place in m4_cb_bb

// How many levels may be built from nothing side by side (WINMAC_M4_RT_SIDE, 8; 0: as many as an order has, up to 256). The next one waits until they are done.
//
// On an M3 Max the GPU never got done with an order that built 256 of them at once, in the first minute, where the title loads its world. Their corners were all in order, and the GPU had not written a single size:
// it stood in the builds. The M3 Pro stood in one with 37 levels, about 17 of them new, and an M5 Pro did so twice, both times where a world begins. One order in between with 416 went through in 237 ms. What
// Metal's builder waits for in there nobody outside of Apple can see. But the more of them run at once, the more its programs have to share the cores of the chip.
//
// In play an order builds 1.6 to 3.4 of them from nothing and refits the others (counted in the logs of an M4 Pro and an M4), so this makes hardly any of those wait. Refitted ones are not counted: they go once
// through a tree that is there already. That fewer at once keep the GPU from standing is not shown. It happens far too seldom for a test.
static int sb_side(void)
{
    static int most = -1;
    if (most < 0) { const char *const e = getenv("WINMAC_M4_RT_SIDE"); const int n = e ? atoi(e) : 8; most = n < 0 ? 8 : n; }
    return most;
}
static u64 sb_waits;                                                                // submit_lock held
static int sb_wait(int before, int is_new)          // `before`: so many are being built from nothing by now
{
    if (!is_new || !sb_side() || before < sb_side()) return 0;
    sb_waits++;
    return 1;
}

static inline void sb_none(void) { memset(&sb_open, 0, offsetof(struct sb_list, part)); }
static inline void sb_level(int refit) { sb_open.levels++; sb_open.refits += refit != 0; }
static inline void sb_geometry(const uint8_t *corners, u64 triangles)               // of the level that was told last
{
    if (sb_open.all++ < SB_PARTS) sb_open.part[sb_open.n++] = (struct sb_part){ corners, (uint32_t)triangles, sb_open.levels };
}
static inline void sb_size(const uint8_t *there) { if (sb_open.asked++ < SB_SIZES) sb_open.size[sb_open.sizes++] = there; }
static void sb_close(int place)                     // the open order gets its place among the last ones
{
    struct sb_list *const l = &sb_orders[place];
    memcpy(l, &sb_open, offsetof(struct sb_list, part));
    memcpy(l->part, sb_open.part, sb_open.n * sizeof *l->part);
    memcpy(l->size, sb_open.size, sb_open.sizes * sizeof *l->size);
    sb_none();
}
// What stands there now. Not through the pointer: the memory may have been given back since, and nothing may fail here.
static int sb_read(const uint8_t *here, void *to, size_t bytes)
{
    mach_vm_size_t got = 0;
    return here && mach_vm_read_overwrite(mach_task_self(), (mach_vm_address_t)(uintptr_t)here, bytes, (mach_vm_address_t)(uintptr_t)to, &got) == KERN_SUCCESS && got == bytes;
}
struct sb_found { uint32_t points, none, narrow, wild, other, unread, written; u64 triangles, largest; float far; };
static void sb_look(const struct sb_list *l, uint32_t n, struct sb_found *f)
{
    enum { AT_ONCE = 400 };
    float c[9 * AT_ONCE];
    u64 seen = 0;
    for (uint32_t i = 0; i < n;) {
        const uint32_t level = l->part[i].level, wild_before = f->wild;
        float low[3] = { INFINITY, INFINITY, INFINITY }, high[3] = { -INFINITY, -INFINITY, -INFINITY };
        u64 has = 0;
        for (; i < n && l->part[i].level == level; i++) {
            const struct sb_part p = l->part[i];
            has += p.triangles;
            if (!p.triangles) f->none++;
            else if (!p.corners) f->other++;
            for (uint32_t t = 0, m; p.corners && t < p.triangles; t += m) {
                m = p.triangles - t < AT_ONCE ? p.triangles - t : AT_ONCE;
                if (seen >= SB_LOOK || !sb_read(p.corners + 36ull * t, c, 36ull * m)) { f->unread++; break; }
                seen += m;
                for (const float *q = c; q < c + 9 * m; q += 9) {
                    int same = 0;
                    for (int k = 0; k < 3; k++) {
                        const float *const a = q + 3 * k, *const b = q + 3 * ((k + 1) % 3);
                        same |= a[0] == b[0] && a[1] == b[1] && a[2] == b[2];
                        f->wild += !(fabsf(a[0]) <= 100000 && fabsf(a[1]) <= 100000 && fabsf(a[2]) <= 100000);
                        for (int x = 0; x < 3; x++) {
                            if (a[x] < low[x]) low[x] = a[x];
                            if (a[x] > high[x]) high[x] = a[x];
                            if (fabsf(a[x]) > f->far) f->far = fabsf(a[x]);
                        }
                    }
                    f->narrow += same;
                }
            }
        }
        f->triangles += has;
        if (has > f->largest) f->largest = has;
        f->points += f->wild == wild_before && low[0] == high[0] && low[1] == high[1] && low[2] == high[2];
    }
    for (uint32_t i = 0; i < l->sizes && i < SB_SIZES; i++) { u64 v = 0; f->written += sb_read(l->size[i], &v, sizeof v) && v; }
}
// `place`: of the order in m4_cb_bb. On the handlers' threads and the watcher's.
static void sb_say(int place, u64 submission, const char *queue)
{
    static _Atomic int times;
    if (place < 0 || place >= SB_ORDERS) return;
    const struct sb_list *const l = &sb_orders[place];
    const uint32_t n = l->n < SB_PARTS ? l->n : SB_PARTS, all = l->all, asked = l->asked;
    if (!l->levels || atomic_fetch_add(&times, 1) >= SB_SAID) return;
    struct sb_found f = { 0 };
    sb_look(l, n, &f);
    char more[260] = "";
    int k = 0;
    if (f.other) k += snprintf(more, sizeof more, "; %u geometries are not from the copy", f.other);
    if (f.unread) k += snprintf(more + k, sizeof more - (size_t)k, "; %u could not be read to the end", f.unread);
    if (all > n) k += snprintf(more + k, sizeof more - (size_t)k, "; only the first %u of %u geometries were noted", n, all);
    if (asked > SB_SIZES) snprintf(more + k, sizeof more - (size_t)k, "; only the first %u of %u sizes were noted", (uint32_t)SB_SIZES, asked);
    hf_sag("[winmac-hang] order of submission %llu (%s queue): it builds %u bottom levels of ray tracing structures, %u of them refitted, from %u geometries with %llu triangles, the largest level has %llu. As their "
           "corners stand there now: levels on one point %u, triangles with two corners in one place %u, corners that nobody can mean %u, the farthest %.6g out; geometries without a triangle %u. Of the %u sizes "
           "behind the builds the GPU has written %u%s\n", (unsigned long long)submission, queue, l->levels, l->refits, all, (unsigned long long)f.triangles, (unsigned long long)f.largest,
           f.points, f.narrow, f.wild, (double)f.far, f.none, asked, f.written, more);
}
