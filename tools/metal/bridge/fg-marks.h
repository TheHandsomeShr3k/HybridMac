// The title's marks on a made picture. A title may hand its displays over as a picture of their own (a Series S does), and the bridge lays it over the
// world. A made picture stands half way between two real ones, but only the next real one's displays are there. An arrow over a head was then already
// where the head will be, on every second picture: it shook against what it marks. So the marks that go with the world are drawn half way as well.
// What stands still, what only changes, and what is part of something large (the map, a menu), is drawn as it is.
// Included twice by tools/macos/metal-bridge.sh: with FG_MARKS_LINES as the lines of the program it makes for frame generation, then as code.
#ifdef FG_MARKS_LINES
// The plane is looked at in tiles, at most 120 across and as many down as it is high: 68 in 16:9, 75 in 16:10, 50 in 21:9. A mark is what stands alone: tiles that
// touch each other and nothing else, less than 12 down and less than 32 across. That wide, for a mark is also a button with some words beside it, at the thing it
// belongs to. Reading all of a 4K plane is what this costs, so most of it is only glanced at.
@"constant int MK_ACROSS = 120, MK_MOST = 64, MK_WIDE = 32, MK_HIGH = 12, MK_PIECES = 128;\n"
// `size`: the plane's; `motion`: its pixels for one of the motion's; `view`: the size of the motion's picture; `side`: a tile's; `part`: how far back a mark
// goes, of the way it came; `anew`: the picture before is not known; `down`: how many rows of tiles there are.
@"struct MkAsk { float2 size, motion, view; float side, part; uint anew, bare; int down, spare; };\n"
@"struct MkTile { float mass, x, y, xx, yy, r, g, b, left, top, right, bottom; };\n"
// `x`, `y`: its middle; `x0` to `y1`: where it ends, in pixels; `rows`: which of its tiles are the mark's, from the left.
@"struct MkMark { float x, y, xx, yy, mass, r, g, b, x0, y0, x1, y1, dx, dy; int left, top, wide, high; uint rows[12]; };\n"
@"struct MkMarks { uint count; MkMark at[64]; };\n"
@"struct MkGo { float left, top, right, bottom, dx, dy; uint id; };\n"
@"struct MkGoing { uint corners, count, first, base; MkGo at[64]; };\n"
// 1: whether there may be something in a tile. 32 looks, two in each of 16 blocks of 4 x 4 pixels: every column and every row of blocks has some, and a disc of
// 10 pixels cannot lie between them (counted, for tiles of 32; one of 12 for tiles of 44). Something flat or thin still can, up to 20 pixels across, if it has no
// edge around it: such a mark is missed for a picture now and then, and is drawn as it is. Each look is where four pixels meet, and takes all four in.
@"kernel void mk_glance(texture2d<half> plane [[texture(0)]], constant MkAsk &a [[buffer(0)]], device uchar *hint [[buffer(1)]],\n"
@"    device uchar *goes [[buffer(2)]], device MkMarks &now [[buffer(3)]], device MkGoing &going [[buffer(4)]], device uint *bits [[buffer(5)]],\n"
@"    uint2 at [[thread_position_in_grid]]) {\n"
@"    constexpr sampler s(coord::pixel, filter::linear, address::clamp_to_zero);\n"
@"    int i = int(at.y) * MK_ACROSS + int(at.x);\n"
@"    if (i == 0) { now.count = 0; going.corners = 4; going.count = 0; going.first = 0; going.base = 0; }\n"
@"    if ((at.x & 31u) == 0u) bits[at.y * 4u + (at.x >> 5)] = 0;\n"
@"    goes[i] = 0;\n"
@"    float2 from = float2(at) * a.side;\n"
@"    float cell = a.side / 32.0f;\n"
@"    half most = 0;\n"
@"    for (int k = 0; k < 16; k++) {\n"
@"        int r = (k & 1) << 3 | (k & 2) << 1 | (k & 4) >> 1 | k >> 3;\n"
@"        most = max(most, plane.sample(s, ceil(from + float2(float(2 * k + 1), float(2 * r + 1)) * cell)).a);\n"
@"        most = max(most, plane.sample(s, ceil(from + float2(float(2 * (k ^ 1) + 1), float(2 * (r ^ 1) + 1)) * cell)).a);\n"
@"    }\n"
@"    hint[i] = uchar(most > 0.0h);\n"
@"}\n"
// 2: whether there is, for those and all around them: one look for each 4 x 4 pixels, up to the first that finds something. A bit for each tile.
@"kernel void mk_tiles(texture2d<float> plane [[texture(0)]], constant MkAsk &a [[buffer(0)]], device const uchar *hint [[buffer(1)]],\n"
@"    device atomic_uint *bits [[buffer(5)]], uint2 at [[thread_position_in_grid]]) {\n"
@"    constexpr sampler s(coord::pixel, filter::linear, address::clamp_to_zero);\n"
@"    int x = int(at.x), y = int(at.y);\n"
@"    uint any = 0;\n"
@"    for (int v = max(y - 1, 0); v <= min(y + 1, a.down - 1); v++) for (int h = max(x - 1, 0); h <= min(x + 1, MK_ACROSS - 1); h++) any |= hint[v * MK_ACROSS + h];\n"
@"    if (any == 0u) return;\n"
@"    float2 from = float2(at) * a.side;\n"
@"    float most = 0;\n"
@"    for (float v = 2; v < a.side && most <= 0.02f; v += 4) for (float h = 2; h < a.side; h += 32) for (int k = 0; k < 8; k++) {\n"
@"        float p = h + float(k) * 4;\n"
@"        float c = plane.sample(s, from + float2(p, v)).a;\n"
@"        most = max(most, p < a.side ? c : 0.0f);\n"
@"    }\n"
@"    if (most > 0.02f) atomic_fetch_or_explicit(&bits[y * 4 + (x >> 5)], 1u << uint(x & 31), memory_order_relaxed);\n"
@"}\n"
// The 63 tiles from 31 to the left of `x` in row `y` of `down`, the first in the lowest bit.
@"static ulong mk_row(device const uint *bits, int x, int y, int down) {\n"
@"    if (y < 0 || y >= down) return 0ul;\n"
@"    int from = x - 31, w = from >> 5, by = from & 31;\n"
@"    ulong low = w < 0 ? 0ul : ulong(bits[y * 4 + w]), mid = w > 2 ? 0ul : ulong(bits[y * 4 + w + 1]), high = w > 1 ? 0ul : ulong(bits[y * 4 + w + 2]);\n"
@"    ulong row = low | mid << 32;\n"
@"    return (by == 0 ? row : row >> uint(by) | high << uint(64 - by)) & 0x7ffffffffffffffful;\n"
@"}\n"
@"static ulong mk_beside(ulong r) { return r | r << 1 | r >> 1; }\n"
// 3: the marks. The first tile of a mark's first row looks for the others, from the row above it to the twelfth.
@"kernel void mk_marks(constant MkAsk &a [[buffer(0)]], device MkMarks &now [[buffer(3)]], device const uint *bits [[buffer(5)]], uint2 at [[thread_position_in_grid]]) {\n"
@"    int x = int(at.x), y = int(at.y);\n"
@"    if ((bits[y * 4 + (x >> 5)] >> uint(x & 31) & 1u) == 0u) return;\n"
@"    ulong there[13], mark[13];\n"
@"    there[0] = mk_row(bits, x, y - 1, a.down); there[1] = mk_row(bits, x, y, a.down);\n"
@"    if ((there[0] & 7ul << 30) != 0ul || (there[1] & 1ul << 30) != 0ul) return;\n"
@"    for (int r = 2; r < 13; r++) there[r] = mk_row(bits, x, y + r - 1, a.down);\n"
@"    for (int r = 0; r < 13; r++) mark[r] = 0ul;\n"
@"    mark[1] = 1ul << 31;\n"
@"    ulong all = 0ul, more = 1ul;\n"
@"    for (int turn = 0; turn < 64 && more != 0ul; turn++) {\n"
@"        more = 0ul; all = 0ul;\n"
@"        for (int r = 1; r < 13; r++) { ulong had = mark[r]; mark[r] = had | (mk_beside(had | mark[r - 1]) & there[r]); more |= mark[r] ^ had; }\n"
@"        for (int r = 11; r >= 0; r--) { ulong had = mark[r]; mark[r] = had | (mk_beside(had | mark[r + 1]) & there[r]); more |= mark[r] ^ had; }\n"
@"        for (int r = 0; r < 13; r++) all |= mark[r];\n"
@"        if (mark[0] != 0ul || mark[12] != 0ul || (all & (1ul << 62 | 1ul)) != 0ul) return;\n"
@"    }\n"
@"    int first = int(ctz(all)), wide = 64 - int(clz(all)) - first, high = 0;\n"
@"    if (more != 0ul || wide >= MK_WIDE || int(ctz(mark[1])) != 31) return;\n"
@"    for (int r = 1; r < 12; r++) if (mark[r] != 0ul) high = r;\n"
@"    uint n = atomic_fetch_add_explicit((device atomic_uint *)&now.count, 1u, memory_order_relaxed);\n"
@"    if (n >= uint(MK_MOST)) return;\n"
@"    device MkMark &m = now.at[n];\n"
@"    m.left = x - 31 + first; m.top = y; m.wide = wide; m.high = high; m.dx = 0; m.dy = 0;\n"
@"    for (int r = 0; r < MK_HIGH; r++) m.rows[r] = r < 11 ? uint(mark[r + 1] >> uint(first)) : 0u;\n"
@"}\n"
// 4: how much there is in each mark, where, and of what colour. A group for each, a thread for each tile.
@"kernel void mk_sums(texture2d<float> plane [[texture(0)]], constant MkAsk &a [[buffer(0)]], device MkMarks &now [[buffer(3)]],\n"
@"    uint which [[threadgroup_position_in_grid]], uint me [[thread_index_in_threadgroup]], uint all [[threads_per_threadgroup]]) {\n"
@"    constexpr sampler s(coord::pixel, filter::linear, address::clamp_to_zero);\n"
@"    threadgroup MkTile part[MK_PIECES];\n"
@"    if (which >= min(now.count, uint(MK_MOST))) return;\n"
@"    device MkMark &m = now.at[which];\n"
@"    int wide = m.wide, tiles = wide * m.high;\n"
@"    float2 corner = float2(float(m.left), float(m.top)) * a.side;\n"
@"    MkTile sum = { 0, 0, 0, 0, 0, 0, 0, 0, 1e6f, 1e6f, -1e6f, -1e6f };\n"
@"    for (int i = int(me); i < tiles; i += int(all)) {\n"
@"        int h = i % wide, v = i / wide;\n"
@"        if ((m.rows[v] >> uint(h) & 1u) == 0u) continue;\n"
@"        float2 off = float2(float(h), float(v)) * a.side;\n"
@"        MkTile t = { 0, 0, 0, 0, 0, 0, 0, 0, 1e6f, 1e6f, -1e6f, -1e6f };\n"
@"        for (float y = 1; y < a.side; y += 2) for (float first = 1; first < a.side; first += 32) {\n"
@"            float4 c[16];\n"
@"            for (int k = 0; k < 16; k++) c[k] = plane.sample(s, corner + off + float2(first + float(k) * 2, y));\n"
@"            for (int k = 0; k < 16; k++) {\n"
@"                float x = first + float(k) * 2, w = x < a.side ? c[k].a : 0.0f;\n"
@"                t.mass += w; t.x += w * x; t.y += w * y; t.xx += w * x * x; t.yy += w * y * y;\n"
@"                t.r += w * c[k].r; t.g += w * c[k].g; t.b += w * c[k].b;\n"
// A look takes in two pixels across and down. What it is short of, is taken to be missing on the outside, so an edge is told to parts of a pixel.
@"                if (w > 0.02f) { t.left = min(t.left, x - 2 * w); t.top = min(t.top, y - 2 * w); t.right = max(t.right, x + 2 * w); t.bottom = max(t.bottom, y + 2 * w); }\n"
@"            }\n"
@"        }\n"
@"        sum.mass += t.mass; sum.x += t.mass * off.x + t.x; sum.y += t.mass * off.y + t.y;\n"
@"        sum.xx += t.mass * off.x * off.x + 2 * off.x * t.x + t.xx; sum.yy += t.mass * off.y * off.y + 2 * off.y * t.y + t.yy;\n"
@"        sum.r += t.r; sum.g += t.g; sum.b += t.b;\n"
@"        sum.left = min(sum.left, off.x + t.left); sum.top = min(sum.top, off.y + t.top); sum.right = max(sum.right, off.x + t.right); sum.bottom = max(sum.bottom, off.y + t.bottom);\n"
@"    }\n"
@"    part[me] = sum;\n"
@"    threadgroup_barrier(mem_flags::mem_threadgroup);\n"
@"    if (me != 0u) return;\n"
@"    for (int i = 1; i < min(int(all), tiles); i++) {\n"
@"        MkTile t = part[i];\n"
@"        sum.mass += t.mass; sum.x += t.x; sum.y += t.y; sum.xx += t.xx; sum.yy += t.yy; sum.r += t.r; sum.g += t.g; sum.b += t.b;\n"
@"        sum.left = min(sum.left, t.left); sum.top = min(sum.top, t.top); sum.right = max(sum.right, t.right); sum.bottom = max(sum.bottom, t.bottom);\n"
@"    }\n"
@"    float x = sum.x / sum.mass, y = sum.y / sum.mass;\n"
@"    m.xx = max(sum.xx / sum.mass - x * x, 0.0f); m.yy = max(sum.yy / sum.mass - y * y, 0.0f);\n"
@"    m.x = x + corner.x; m.y = y + corner.y; m.mass = sum.mass;\n"
@"    m.r = sum.r / sum.mass; m.g = sum.g / sum.mass; m.b = sum.b / sum.mass;\n"
@"    m.x0 = corner.x + sum.left + 1; m.y0 = corner.y + sum.top + 1; m.x1 = corner.x + sum.right - 1; m.y1 = corner.y + sum.bottom - 1;\n"
@"}\n"
// 5: which mark of the picture before each one was, and how far it came. It looks the same, and it moved as it did before or as the world does there. One that
// comes or goes has the same form and colour, and more or less of it.
@"static bool mk_same(MkMark p, MkMark q) {\n"
@"    float most = max(p.mass, q.mass), less = most - min(p.mass, q.mass), x = abs(p.xx - q.xx) - 2.0f, y = abs(p.yy - q.yy) - 2.0f, wide = max(p.xx, q.xx), high = max(p.yy, q.yy);\n"
@"    float c = abs(p.r - q.r) + abs(p.g - q.g) + abs(p.b - q.b);\n"
@"    return x <= 0.15f * wide && y <= 0.15f * high && c < 0.12f && (less <= 0.12f * most || (less <= 0.6f * most && x <= 0.03f * wide && y <= 0.03f * high && c < 0.04f));\n"
@"}\n"
// Whether it moved as a whole: both ends went the way its middle did. A number that counts and a line that is being written stand still at one end.
@"static bool mk_whole(float middle, float one, float other) {\n"
@"    return abs(middle) < 1.0f || min(one * sign(middle), other * sign(middle)) > 0.25f * abs(middle);\n"
@"}\n"
@"static float mk_odd(float2 d, float2 last, thread const float2 *world) {\n"
@"    float o = length(d - last);\n"
@"    for (int k = 0; k < 5; k++) o = min(o, length(d - world[k]));\n"
@"    return o;\n"
@"}\n"
// Not isfinite(): the fast arithmetic these programs are made with takes it for true and leaves it out.
@"static bool mk_finite(float v) { return (as_type<uint>(v) & 0x7f800000u) != 0x7f800000u; }\n"
@"kernel void mk_match(texture2d<float, access::read> motion [[texture(1)]], constant MkAsk &a [[buffer(0)]], device uchar *goes [[buffer(2)]],\n"
@"    device MkMarks &now [[buffer(3)]], device MkGoing &going [[buffer(4)]],\n"
@"    device const MkMarks &before [[buffer(6)]], device atomic_uint *told [[buffer(7)]], uint me [[thread_position_in_grid]]) {\n"
@"    int i = int(me), n = int(min(now.count, uint(MK_MOST))), was = a.anew != 0u ? 0 : int(min(before.count, uint(MK_MOST)));\n"
// One with nothing in its sums has nothing to go by, only a division by nothing: no mark, and it stays where it is.
@"    if (i >= n || now.at[i].mass <= 0.0f) return;\n"
@"    atomic_fetch_add_explicit(&told[0], 1u, memory_order_relaxed);\n"
@"    MkMark m = now.at[i];\n"
@"    float2 at = float2(m.x, m.y), world[5];\n"
@"    for (int k = 0; k < 5; k++) {\n"
@"        float2 off = float2(k == 1 ? -1.0f : k == 2 ? 1.0f : 0.0f, k == 3 ? -1.0f : k == 4 ? 1.0f : 0.0f) * float2(float(m.wide), float(m.high)) * a.side * 0.5f;\n"
@"        float2 p = clamp((at + off) / a.size, float2(0.0f), float2(0.9999f)) * a.view;\n"
@"        float4 v = motion.read(uint2(uint(p.x), uint(p.y)));\n"
@"        world[k] = mk_finite(v.x) && mk_finite(v.y) ? float2(-v.x, -v.y) * a.motion : float2(0.0f);\n"
@"    }\n"
@"    float best = 1e9f, next = 1e9f;\n"
@"    int with = -1;\n"
@"    for (int j = 0; j < was; j++) {\n"
@"        MkMark q = before.at[j];\n"
@"        if (!mk_same(m, q)) continue;\n"
@"        float o = mk_odd(at - float2(q.x, q.y), float2(q.dx, q.dy), world);\n"
@"        if (o < best) { next = best; best = o; with = j; } else next = min(next, o);\n"
@"    }\n"
@"    if (with < 0) return;\n"
@"    MkMark q = before.at[with];\n"
@"    float2 d = at - float2(q.x, q.y);\n"
@"    float far = length(d);\n"
@"    if (!mk_whole(d.x, m.x0 - q.x0, m.x1 - q.x1) || !mk_whole(d.y, m.y0 - q.y0, m.y1 - q.y1)) return;\n"
// Two it could be, or one that fits another better: it stays where it is.
@"    bool told_apart = next >= best * 1.5f + 4.0f;\n"
@"    for (int k = 0; k < n && told_apart; k++) if (k != i && mk_same(now.at[k], q)) told_apart = mk_odd(float2(now.at[k].x - q.x, now.at[k].y - q.y), float2(q.dx, q.dy), world) >= best;\n"
@"    if (told_apart) { now.at[i].dx = d.x; now.at[i].dy = d.y; }\n"
@"    if (told_apart && far < 1.0f) return;\n"
// So does one that jumps (an icon that went out here and on there), once: if it goes on like that, it moves.
@"    if (!told_apart || best > far * 0.5f + a.side) { atomic_fetch_add_explicit(&told[2], 1u, memory_order_relaxed); return; }\n"
@"    atomic_fetch_add_explicit(&told[1], 1u, memory_order_relaxed);\n"
@"    for (int v = 0; v < m.high; v++) for (int h = 0; h < m.wide; h++) {\n"
@"        int k = (m.top + v) * MK_ACROSS + m.left + h;\n"
@"        if ((m.rows[v] >> uint(h) & 1u) != 0u) goes[k] = uchar(i + 1);\n"
@"    }\n"
@"    uint k = atomic_fetch_add_explicit((device atomic_uint *)&going.count, 1u, memory_order_relaxed);\n"
@"    MkGo g = { float(m.left) * a.side, float(m.top) * a.side, float(m.left + m.wide) * a.side, float(m.top + m.high) * a.side, d.x, d.y, uint(i + 1) };\n"
@"    going.at[k] = g;\n"
@"}\n"
// Drawn: first the plane without the marks that go, then each of those by itself, back by its part of the way.
@"static uint mk_goes(device const uchar *goes, constant MkAsk &a, float2 uv) {\n"
@"    int2 t = clamp(int2(uv * a.size / a.side), int2(0), int2(MK_ACROSS - 1, a.down - 1));\n"
@"    return goes[t.y * MK_ACROSS + t.x];\n"
@"}\n"
@"static float4 mk_shown(texture2d<float> plane, float2 uv) {\n"
@"    float4 sum = overlay_sum(plane, uv);\n"
@"    return float4(sum.rgb / max(sum.a, 1e-5f), sum.a);\n"
@"}\n"
@"fragment float4 mk_rest_fragment(V v [[stage_in]], texture2d<float> plane [[texture(0)]], device const uchar *goes [[buffer(0)]],\n"
@"    constant MkAsk &a [[buffer(1)]]) {\n"
@"    return mk_goes(goes, a, v.uv) != 0u ? float4(0.0f) : mk_shown(plane, v.uv);\n"
@"}\n"
@"struct MkV { float4 position [[position]]; float2 uv; uint id [[flat]]; };\n"
@"vertex MkV mk_vertex(uint corner [[vertex_id]], uint i [[instance_id]], device const MkGoing &going [[buffer(0)]], constant MkAsk &a [[buffer(1)]]) {\n"
@"    MkGo g = going.at[i];\n"
@"    float2 p = float2((corner & 1u) != 0u ? g.right : g.left, (corner & 2u) != 0u ? g.bottom : g.top);\n"
@"    float2 to = (p - float2(g.dx, g.dy) * a.part) / a.size;\n"
@"    MkV v; v.position = float4(to.x * 2.0f - 1.0f, 1.0f - to.y * 2.0f, 0.0f, 1.0f); v.uv = p / a.size; v.id = g.id; return v;\n"
@"}\n"
@"fragment float4 mk_fragment(MkV v [[stage_in]], texture2d<float> plane [[texture(0)]], device const uchar *goes [[buffer(0)]],\n"
@"    constant MkAsk &a [[buffer(1)]]) {\n"
@"    return mk_goes(goes, a, v.uv) == v.id ? mk_shown(plane, v.uv) : float4(0.0f);\n"
@"}\n"
#else
struct mk_ask { float size[2], motion[2], view[2], side, part; uint32_t anew, bare; int32_t down, spare; };
enum { MK_ACROSS = 120, MK_DOWN = 75 /* at most */, MK_TILES = MK_ACROSS * MK_DOWN, MK_MOST = 64, MK_PIECES = 128, MK_FLIGHT = 3, MK_STEPS = 5 };
static id<MTLComputePipelineState> mk_run[MK_STEPS];  // its steps, and what draws; there when fg_snap_made is 2
static id<MTLFunction> mk_draws[3];                   // the rest, a mark's corners, a mark
// `goes` and `going` are what a made picture is drawn by. Over the Neural Engine (fg-neural.h) that may still be under way when the next one is looked for, so they take turns.
static struct { __strong id<MTLBuffer> hint, goes[MK_FLIGHT], going[MK_FLIGHT], bits, told, marks[2]; int turn, flight, refused; u64 frame; struct mk_ask ask; } mk;
static void marks_programs(id<MTLLibrary> lib)
{
    static NSString *const step[MK_STEPS] = { @"mk_glance", @"mk_tiles", @"mk_marks", @"mk_sums", @"mk_match" }, *const draw[3] = { @"mk_rest_fragment", @"mk_vertex", @"mk_fragment" };
    NSError *e = nil;
    int have = 0;
    for (int i = 0; i < MK_STEPS; i++) {
        id<MTLFunction> f = [lib newFunctionWithName:step[i]];
        mk_run[i] = f ? [device newComputePipelineStateWithFunction:f error:&e] : nil;
        have += mk_run[i] != nil;
    }
    for (int i = 0; i < 3; i++) have += (mk_draws[i] = [lib newFunctionWithName:draw[i]]) != nil;
    mk.refused = have != MK_STEPS + 3;
    if (mk.refused) fprintf(stderr, "winmac_metal: a made picture's marks stay as the next real one has them: %s\n", e.localizedDescription.UTF8String ?: "a program is not there");
}
// On unless WINMAC_METALFX_FG_MARKS=0, for comparing. With frame generation's clean-up only.
static int marks_on(void)
{
    static int on = -1;
    if (on < 0) { const char *e = getenv("WINMAC_METALFX_FG_MARKS"); on = !e || strcmp(e, "0") != 0; }
    return on && fg_clean();
}
// Finds the marks of this picture's displays, and which of the picture before each was. `mx`, `my`: pixels of the motion's picture, `view_w` x `view_h`, for one
// unit of it. To be called for every real picture; one left out, and nothing is known of the picture before.
static int marks_find(id<MTLCommandBuffer> cb, id<MTLTexture> plane, id<MTLTexture> motion, float mx, float my, NSUInteger view_w, NSUInteger view_h, u64 frame, int fresh)
{
    if (!marks_on() || mk.refused || !mk_run[MK_STEPS - 1] || !motion || !view_w || !view_h || motion.width < view_w || motion.height < view_h) return 0;
    // An even number of pixels: 32 in 16:9 and 16:10, 44 in 21:9. Each look at a mark is where four pixels meet, two pixels from the next. So all of them count, and
    // once, wherever the mark stands. In tiles of 42.7 some counted more than others, and a text that moved seemed to have changed.
    const NSUInteger side = (plane.width + 2 * MK_ACROSS - 1) / (2 * MK_ACROSS) * 2, down = side ? (plane.height + side - 1) / side : 0;
    if (side < 8 || !down || down > MK_DOWN || !(plane.usage & MTLTextureUsageShaderRead)) return 0;
    if (!mk.marks[1]) {
        const MTLResourceOptions own = MTLResourceStorageModePrivate | MTLResourceHazardTrackingModeUntracked, both = MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked;
        mk.hint = [device newBufferWithLength:MK_TILES options:own];
        int missing = 0;
        for (int i = 0; i < MK_FLIGHT; i++) {
            mk.goes[i] = [device newBufferWithLength:MK_TILES options:own];
            mk.going[i] = [device newBufferWithLength:16 + MK_MOST * 28 options:own];
            missing |= !mk.goes[i] || !mk.going[i];
        }
        mk.bits = [device newBufferWithLength:MK_DOWN * 16 options:own];
        mk.told = [device newBufferWithLength:16 options:both];
        for (int i = 0; i < 2; i++) mk.marks[i] = [device newBufferWithLength:4 + MK_MOST * 120 options:own];
        if (missing || !mk.hint || !mk.bits || !mk.told || !mk.marks[0] || !mk.marks[1]) { mk.refused = 1; return 0; }
        make_resident(mk.hint); make_resident(mk.bits); make_resident(mk.told); make_resident(mk.marks[0]); make_resident(mk.marks[1]);
        for (int i = 0; i < MK_FLIGHT; i++) { make_resident(mk.goes[i]); make_resident(mk.going[i]); }
        memset(mk.told.contents, 0, 16);
    }
    const int known = !fresh && mk.frame && frame == mk.frame + 1 && mk.ask.size[0] == plane.width && mk.ask.size[1] == plane.height;
    mk.turn ^= 1;
    mk.flight = (mk.flight + 1) % MK_FLIGHT;
    mk.ask = (struct mk_ask){ .size = { plane.width, plane.height }, .motion = { mx * plane.width / view_w, my * plane.height / view_h }, .view = { view_w, view_h },
                              .side = side, .part = 0.5f, .anew = !known, .down = (int32_t)down };
    id<MTLComputeCommandEncoder> e = [cb computeCommandEncoder];
    [e waitForFence:fence];
    [e setBytes:&mk.ask length:sizeof mk.ask atIndex:0];
    id<MTLBuffer> const all[7] = { mk.hint, mk.goes[mk.flight], mk.marks[mk.turn], mk.going[mk.flight], mk.bits, mk.marks[mk.turn ^ 1], mk.told };
    for (int i = 0; i < 7; i++) [e setBuffer:all[i] offset:0 atIndex:1 + i];
    [e setTexture:plane atIndex:0];
    [e setTexture:motion atIndex:1];
    // Each step reads what the one before it wrote. The first three have a thread for each tile, the sums a group for each mark, the last a thread for each.
    for (int i = 0; i < MK_STEPS; i++) {
        if (i) [e memoryBarrierWithScope:MTLBarrierScopeBuffers];
        [e setComputePipelineState:mk_run[i]];
        if (i == 3) [e dispatchThreadgroups:MTLSizeMake(MK_MOST, 1, 1) threadsPerThreadgroup:MTLSizeMake(MIN(mk_run[i].maxTotalThreadsPerThreadgroup, MK_PIECES), 1, 1)];
        else [e dispatchThreads:i == 4 ? MTLSizeMake(MK_MOST, 1, 1) : MTLSizeMake(MK_ACROSS, down, 1) threadsPerThreadgroup:i == 4 ? MTLSizeMake(32, 1, 1) : MTLSizeMake(8, 4, 1)];
    }
    [e updateFence:fence];
    [e endEncoding];
    mk.frame = frame;
    return 1;
}
// What draws the rest of the plane (0) or a mark (1) into a target of this format, laid over it as overlay_pipeline does.
static id<MTLRenderPipelineState> marks_program(int which, MTLPixelFormat format)
{
    static struct { MTLPixelFormat format; int tried; __strong id<MTLRenderPipelineState> pso[2]; } have[3];
    int i = 0;
    while (i < 3 && have[i].tried && have[i].format != format) i++;
    if (i == 3) return nil;
    if (!have[i].tried) {
        have[i].tried = 1;
        have[i].format = format;
        MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
        MTLRenderPipelineColorAttachmentDescriptor *c = d.colorAttachments[0];
        c.pixelFormat = format;
        c.blendingEnabled = YES;
        c.sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
        c.destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
        c.sourceAlphaBlendFactor = MTLBlendFactorZero;
        c.destinationAlphaBlendFactor = MTLBlendFactorOne;
        for (int k = 0; k < 2; k++) {
            NSError *e = nil;
            d.vertexFunction = k ? mk_draws[1] : fg_guard_fn[0];
            d.fragmentFunction = k ? mk_draws[2] : mk_draws[0];
            have[i].pso[k] = [device newRenderPipelineStateWithDescriptor:d error:&e];
            if (!have[i].pso[k]) fprintf(stderr, "winmac_metal: a made picture's marks for format %lu: %s\n", (unsigned long)format, e.localizedDescription.UTF8String ?: "not to be had");
        }
    }
    return have[i].pso[0] && have[i].pso[1] ? have[i].pso[which] : nil;
}
// Lays the displays over a made picture, after marks_find. `part`: how far back a mark goes, of the way it came (half in the middle). The encoder has to wait for `fence` before its vertices already.
// 0: not done, draw them as they are.
static int marks_draw(id<MTLRenderCommandEncoder> e, id<MTLTexture> plane, MTLPixelFormat format, float part)
{
    // With HDR (hdr-fg.h) by programs of its own, which find its table at buffer 2.
    id<MTLRenderPipelineState> const rest = hdr_now.on ? hdr_mark(0) : marks_program(0, format), one = hdr_now.on ? hdr_mark(1) : marks_program(1, format);
    if (!rest || !one) return 0;
    struct mk_ask ask = mk.ask;
    ask.part = part;
    [e setFragmentTexture:plane atIndex:0];
    [e setFragmentBuffer:mk.goes[mk.flight] offset:0 atIndex:0];
    [e setFragmentBytes:&ask length:sizeof ask atIndex:1];
    [e setRenderPipelineState:rest];
    [e drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [e setVertexBuffer:mk.going[mk.flight] offset:0 atIndex:0];
    [e setVertexBytes:&ask length:sizeof ask atIndex:1];
    [e setRenderPipelineState:one];
    [e drawPrimitives:MTLPrimitiveTypeTriangleStrip indirectBuffer:mk.going[mk.flight] indirectBufferOffset:0];
    return 1;
}
// For the line in the log, every five seconds: how many marks there were, how many of them went back half the way, and how many could not be told.
static int marks_tell(char *to, size_t room, int pictures)
{
    static uint32_t before[3];
    if (!mk.told || !pictures) return 0;
    uint32_t now[3];
    memcpy(now, mk.told.contents, sizeof now);
    const uint32_t seen = now[0] - before[0], went = now[1] - before[1], lost = now[2] - before[2];
    memcpy(before, now, sizeof before);
    return seen ? snprintf(to, room, "; %.1f marks a picture, %.1f of them half way, %.1f not told", (double)seen / pictures, (double)went / pictures, (double)lost / pictures) : 0;
}
#endif
