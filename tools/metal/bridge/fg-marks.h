// The title's marks on a made picture. A title may hand its displays over as a picture of their own (a Series S does), and the bridge lays it over the
// world. A made picture stands half way between two real ones, but only the next real one's displays are there. An arrow over a head was then already
// where the head will be, on every second picture: it shook against what it marks. So the marks that go with the world are drawn half way as well.
// What stands still, what only changes, and what is part of something large (the map, a menu), is drawn as it is.
// Included twice by tools/macos/metal-bridge.sh: with FG_MARKS_LINES as the lines of the program it makes for frame generation, then as code. hdr-fg.h takes the lines once more for what is drawn, and
// leaves the search out with FG_MARKS_DRAWS.
#ifdef FG_MARKS_LINES
// The plane is looked at in tiles, at most 120 across and as many down as it is high: 68 in 16:9, 75 in 16:10, 78 in 20:13, 50 in 21:9. A mark is what stands alone: tiles that
// touch each other and nothing else, less than 12 down and less than 32 across. That wide, for a mark is also a button with some words beside it, at the thing it
// belongs to. Reading all of a 4K plane is what this costs, so most of it is only glanced at.
@"constant int MK_ACROSS = 120, MK_MOST = 64, MK_WIDE = 32, MK_WIDER = 48, MK_HIGH = 12, MK_PIECES = 128, MK_HOLES = 9472;\n"
// `size`: the plane's; `motion`: its pixels for one of the motion's; `view`: the size of the motion's picture; `side`: a tile's; `part`: how far back a mark
// goes, of the way it came; `anew`: the picture before is not known; `down`: how many rows of tiles there are; `more`: with the search (6 and 7).
// `inside`: the title draws its displays into its picture. `plane` is that then, `under` the world as it was before them, and what is there is what the two differ in, as
// fg-guard.h counts it: from 5 of 100 on, below that is a grain or the soft end of a letter.
@"struct MkAsk { float2 size, motion, view; float side, part; uint anew, inside; int down; uint more; };\n"
@"struct MkTile { float mass, x, y, xx, yy, r, g, b, left, top, right, bottom; };\n"
// `x`, `y`: its middle; `x0` to `y1`: where it ends, in pixels; `rows`: which of its tiles are the mark's, from the left, and `far` those from the 33rd on. For the
// search: how the world moved there, at its middle and at its four sides; `how` it was told: 0 not at all, 1 it stands, 2 it goes; `beside`: something that stands is in its tiles.
@"struct MkMark { float x, y, xx, yy, mass, r, g, b, x0, y0, x1, y1, dx, dy; int left, top, wide, high; uint rows[12], far[12]; float2 world[5]; uint how, beside; };\n"
@"static bool mk_has(thread const MkMark &m, int h, int v) { return ((h < 32 ? m.rows[v] >> uint(h) : m.far[v] >> uint(h - 32)) & 1u) != 0u; }\n"
@"struct MkMarks { uint count; MkMark at[64]; };\n"
@"struct MkGo { float left, top, right, bottom, dx, dy; uint id; };\n"
@"struct MkGoing { uint corners, count, first, base; MkGo at[64]; };\n"
@"static float mk_much(float4 c, float4 u) { return smoothstep(0.05f, 0.15f, max(abs(c.r - u.r), max(abs(c.g - u.g), abs(c.b - u.b)))); }\n"
@"static float4 mk_look(texture2d<float> plane, texture2d<float> under, sampler s, float2 p, uint inside) {\n"
@"    float4 c = plane.sample(s, p);\n"
@"    if (inside != 0u) c.a = mk_much(c, under.sample(s, p));\n"
@"    return c;\n"
@"}\n"
// 1: whether there may be something in a tile. 32 looks, two in each of 16 blocks of 4 x 4 pixels: every column and every row of blocks has some, and a disc of
// 10 pixels cannot lie between them (counted, for tiles of 32; one of 12 for tiles of 44). Something flat or thin still can, up to 20 pixels across, if it has no
// edge around it: such a mark is missed for a picture now and then, and is drawn as it is. Each look is where four pixels meet, and takes all four in.
@"kernel void mk_glance(texture2d<half> plane [[texture(0)]], texture2d<half> under [[texture(2)]], constant MkAsk &a [[buffer(0)]], device uchar *hint [[buffer(1)]],\n"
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
@"        float2 p = ceil(from + float2(float(2 * k + 1), float(2 * r + 1)) * cell), q = ceil(from + float2(float(2 * (k ^ 1) + 1), float(2 * (r ^ 1) + 1)) * cell);\n"
@"        half4 c = plane.sample(s, p), o = plane.sample(s, q);\n"
@"        most = max(most, a.inside == 0u ? max(c.a, o.a) : half(max(mk_much(float4(c), float4(under.sample(s, p))), mk_much(float4(o), float4(under.sample(s, q))))));\n"
@"    }\n"
@"    hint[i] = uchar(most > 0.0h);\n"
@"}\n"
// 2: whether there is, for those and all around them: one look for each 4 x 4 pixels, up to the first that finds something. A bit for each tile.
@"kernel void mk_tiles(texture2d<float> plane [[texture(0)]], texture2d<float> under [[texture(2)]], constant MkAsk &a [[buffer(0)]], device const uchar *hint [[buffer(1)]],\n"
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
@"        float c = mk_look(plane, under, s, from + float2(p, v), a.inside).a;\n"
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
@"    for (int r = 0; r < MK_HIGH; r++) { m.rows[r] = r < 11 ? uint(mark[r + 1] >> uint(first)) : 0u; m.far[r] = 0u; }\n"
@"}\n"
#ifndef FG_MARKS_DRAWS
// 3 with `more`: the same for marks of up to 47 tiles, two fifths of the picture: a button with a whole sentence beside it. A row is all 120 tiles here.
@"struct MkRow { ulong low, high; };\n"
@"static MkRow mk_all(device const uint *bits, int y, int down) {\n"
@"    MkRow r = { 0ul, 0ul };\n"
@"    if (y >= 0 && y < down) { r.low = ulong(bits[y * 4]) | ulong(bits[y * 4 + 1]) << 32; r.high = ulong(bits[y * 4 + 2]) | ulong(bits[y * 4 + 3]) << 32; }\n"
@"    return r;\n"
@"}\n"
@"static bool mk_in(MkRow r, int x) { return x >= 0 && ((x < 64 ? r.low >> uint(x) : r.high >> uint(x - 64)) & 1ul) != 0ul; }\n"
// What of `there` is in `had`, in the row beside it or touches one of them.
@"static MkRow mk_grown(MkRow had, MkRow row, MkRow there) {\n"
@"    ulong low = had.low | row.low, high = had.high | row.high;\n"
@"    MkRow r = { had.low | ((low | low << 1 | low >> 1 | high << 63) & there.low), had.high | ((high | high << 1 | high >> 1 | low >> 63) & there.high) };\n"
@"    return r;\n"
@"}\n"
@"kernel void mk_wide(constant MkAsk &a [[buffer(0)]], device MkMarks &now [[buffer(3)]], device const uint *bits [[buffer(5)]], uint2 at [[thread_position_in_grid]]) {\n"
@"    int x = int(at.x), y = int(at.y);\n"
@"    if ((bits[y * 4 + (x >> 5)] >> uint(x & 31) & 1u) == 0u) return;\n"
@"    MkRow there[13], mark[13];\n"
@"    there[0] = mk_all(bits, y - 1, a.down); there[1] = mk_all(bits, y, a.down);\n"
@"    if (mk_in(there[0], x - 1) || mk_in(there[0], x) || mk_in(there[0], x + 1) || mk_in(there[1], x - 1)) return;\n"
@"    for (int r = 2; r < 13; r++) there[r] = mk_all(bits, y + r - 1, a.down);\n"
@"    for (int r = 0; r < 13; r++) { mark[r].low = 0ul; mark[r].high = 0ul; }\n"
@"    if (x < 64) mark[1].low = 1ul << uint(x); else mark[1].high = 1ul << uint(x - 64);\n"
@"    ulong more = 1ul;\n"
@"    int first = x, last = x;\n"
@"    for (int turn = 0; turn < 64 && more != 0ul; turn++) {\n"
@"        more = 0ul;\n"
@"        MkRow all = { 0ul, 0ul };\n"
@"        for (int r = 1; r < 13; r++) { MkRow had = mark[r]; mark[r] = mk_grown(had, mark[r - 1], there[r]); more |= (mark[r].low ^ had.low) | (mark[r].high ^ had.high); }\n"
@"        for (int r = 11; r >= 0; r--) { MkRow had = mark[r]; mark[r] = mk_grown(had, mark[r + 1], there[r]); more |= (mark[r].low ^ had.low) | (mark[r].high ^ had.high); }\n"
@"        for (int r = 0; r < 13; r++) { all.low |= mark[r].low; all.high |= mark[r].high; }\n"
@"        first = all.low != 0ul ? int(ctz(all.low)) : 64 + int(ctz(all.high));\n"
@"        last = all.high != 0ul ? 127 - int(clz(all.high)) : 63 - int(clz(all.low));\n"
@"        if ((mark[0].low | mark[0].high | mark[12].low | mark[12].high) != 0ul || last - first + 1 >= MK_WIDER) return;\n"
@"    }\n"
@"    if (more != 0ul || (mark[1].low != 0ul ? int(ctz(mark[1].low)) : 64 + int(ctz(mark[1].high))) != x) return;\n"
@"    int high = 0;\n"
@"    for (int r = 1; r < 12; r++) if ((mark[r].low | mark[r].high) != 0ul) high = r;\n"
@"    uint n = atomic_fetch_add_explicit((device atomic_uint *)&now.count, 1u, memory_order_relaxed);\n"
@"    if (n >= uint(MK_MOST)) return;\n"
@"    device MkMark &m = now.at[n];\n"
@"    m.left = first; m.top = y; m.wide = last - first + 1; m.high = high; m.dx = 0; m.dy = 0;\n"
@"    for (int r = 0; r < MK_HIGH; r++) {\n"
@"        MkRow row = mark[min(r + 1, 12)];\n"
@"        ulong of = first == 0 ? row.low : first < 64 ? row.low >> uint(first) | row.high << uint(64 - first) : row.high >> uint(first - 64);\n"
@"        m.rows[r] = r < 11 ? uint(of) : 0u; m.far[r] = r < 11 ? uint(of >> 32) : 0u;\n"
@"    }\n"
@"}\n"
#endif
// 4: how much there is in each mark, where, and of what colour. A group for each, a thread for each tile.
@"kernel void mk_sums(texture2d<float> plane [[texture(0)]], texture2d<float> under [[texture(2)]], constant MkAsk &a [[buffer(0)]], device MkMarks &now [[buffer(3)]],\n"
@"    uint which [[threadgroup_position_in_grid]], uint me [[thread_index_in_threadgroup]], uint all [[threads_per_threadgroup]]) {\n"
@"    constexpr sampler s(coord::pixel, filter::linear, address::clamp_to_zero);\n"
@"    threadgroup MkTile part[MK_PIECES];\n"
@"    if (which >= min(now.count, uint(MK_MOST))) return;\n"
@"    device MkMark &m = now.at[which];\n"
@"    MkMark is = m;\n"
@"    int wide = m.wide, tiles = wide * m.high;\n"
@"    float2 corner = float2(float(m.left), float(m.top)) * a.side;\n"
@"    MkTile sum = { 0, 0, 0, 0, 0, 0, 0, 0, 1e6f, 1e6f, -1e6f, -1e6f };\n"
@"    for (int i = int(me); i < tiles; i += int(all)) {\n"
@"        int h = i % wide, v = i / wide;\n"
@"        if (!mk_has(is, h, v)) continue;\n"
@"        float2 off = float2(float(h), float(v)) * a.side;\n"
@"        MkTile t = { 0, 0, 0, 0, 0, 0, 0, 0, 1e6f, 1e6f, -1e6f, -1e6f };\n"
@"        for (float y = 1; y < a.side; y += 2) for (float first = 1; first < a.side; first += 32) {\n"
@"            float4 c[16];\n"
@"            for (int k = 0; k < 16; k++) c[k] = mk_look(plane, under, s, corner + off + float2(first + float(k) * 2, y), a.inside);\n"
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
@"static bool mk_same(MkMark p, MkMark q, uint more) {\n"
@"    float most = max(p.mass, q.mass), less = most - min(p.mass, q.mass), x = abs(p.xx - q.xx) - 2.0f, y = abs(p.yy - q.yy) - 2.0f, wide = max(p.xx, q.xx), high = max(p.yy, q.yy);\n"
@"    float c = abs(p.r - q.r) + abs(p.g - q.g) + abs(p.b - q.b);\n"
@"    return x <= 0.15f * wide && y <= 0.15f * high && c < 0.12f && (less <= 0.12f * most || (less <= (more != 0u ? 0.92f : 0.6f) * most && x <= 0.03f * wide && y <= 0.03f * high && c < 0.04f));\n"
@"}\n"
// Whether it moved as a whole: both ends went the way its middle did. A number that counts and a line that is being written stand still at one end.
@"static bool mk_whole(float middle, float one, float other, float least) {\n"
@"    return abs(middle) < least || min(one * sign(middle), other * sign(middle)) > 0.25f * abs(middle);\n"
@"}\n"
@"static float mk_odd(float2 d, float2 last, thread const float2 *world) {\n"
@"    float o = length(d - last);\n"
@"    for (int k = 0; k < 5; k++) o = min(o, length(d - world[k]));\n"
@"    return o;\n"
@"}\n"
// Not isfinite(): the fast arithmetic these programs are made with takes it for true and leaves it out.
@"static bool mk_finite(float v) { return (as_type<uint>(v) & 0x7f800000u) != 0x7f800000u; }\n"
// With `more`: a mark that went goes on as it did, or as the world does, also if it looks different all at once: a button that is pressed. Then its box has to say so, about as large as before.
@"static float2 mk_box(thread const MkMark &m, thread const MkMark &q) { return float2(m.x0 + m.x1 - q.x0 - q.x1, m.y0 + m.y1 - q.y0 - q.y1) * 0.5f; }\n"
@"static void mk_pressed(device MkMarks &now, device const MkMarks &before, int i, int was, thread const float2 *world, uint more) {\n"
@"    if (more == 0u) return;\n"
@"    MkMark m = now.at[i];\n"
@"    float best = 2.0f;\n"
@"    for (int j = 0; j < was; j++) {\n"
@"        MkMark q = before.at[j];\n"
@"        float wide = max(m.x1 - m.x0, q.x1 - q.x0), high = max(m.y1 - m.y0, q.y1 - q.y0);\n"
@"        if (q.how != 2u || abs(m.x1 - m.x0 - q.x1 + q.x0) > 0.25f * wide || abs(m.y1 - m.y0 - q.y1 + q.y0) > 0.25f * high) continue;\n"
@"        float2 d = mk_box(m, q);\n"
@"        float o = min(mk_odd(d, float2(q.dx, q.dy), world), length(d - float2(q.dx, q.dy) + q.world[0] - world[0]));\n"
@"        if (o < best && length(d) >= 1.0f) { best = o; now.at[i].dx = d.x; now.at[i].dy = d.y; now.at[i].how = 2u; }\n"
@"    }\n"
@"}\n"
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
@"    if (a.more != 0u) { now.at[i].how = 0u; now.at[i].beside = 0u; for (int k = 0; k < 5; k++) now.at[i].world[k] = world[k]; }\n"
@"    float best = 1e9f, next = 1e9f, least = a.more != 0u ? 0.5f : 1.0f;\n"
@"    int with = -1;\n"
@"    for (int j = 0; j < was; j++) {\n"
@"        MkMark q = before.at[j];\n"
@"        if (!mk_same(m, q, a.more)) continue;\n"
@"        float o = mk_odd(at - float2(q.x, q.y), float2(q.dx, q.dy), world);\n"
@"        if (o < best) { next = best; best = o; with = j; } else next = min(next, o);\n"
@"    }\n"
@"    bool cut = a.more != 0u && (m.x0 < 2.0f || m.y0 < 2.0f || m.x1 > a.size.x - 2.0f || m.y1 > a.size.y - 2.0f);\n"
@"    if (cut) return;\n"
@"    if (with < 0) { mk_pressed(now, before, i, was, world, a.more); return; }\n"
@"    MkMark q = before.at[with];\n"
@"    float2 d = at - float2(q.x, q.y);\n"
@"    float far = length(d);\n"
@"    if ((a.more == 0u || far >= 1.0f) && (!mk_whole(d.x, m.x0 - q.x0, m.x1 - q.x1, least) || !mk_whole(d.y, m.y0 - q.y0, m.y1 - q.y1, least))) { mk_pressed(now, before, i, was, world, a.more); return; }\n"
// Two it could be, or one that fits another better: it stays where it is.
@"    bool told_apart = next >= best * 1.5f + 4.0f;\n"
@"    for (int k = 0; k < n && told_apart; k++) if (k != i && mk_same(now.at[k], q, a.more)) told_apart = mk_odd(float2(now.at[k].x - q.x, now.at[k].y - q.y), float2(q.dx, q.dy), world) >= best;\n"
// One that comes in or goes out is more in some places than in others, and its middle by that is a little off: then the middle of its box.
@"    if (a.more != 0u && abs(m.mass - q.mass) > 0.12f * max(m.mass, q.mass)) d = mk_box(m, q);\n"
@"    if (told_apart) { now.at[i].dx = d.x; now.at[i].dy = d.y; }\n"
@"    if (told_apart && far < 1.0f) { if (a.more != 0u) now.at[i].how = 1u; return; }\n"
// So does one that jumps (an icon that went out here and on there), once: if it goes on like that, it moves.
// With `more` one that did not go before has to go nearly as the world does, or it is a line of a menu that is chosen instead of another.
@"    float room = a.more != 0u && q.how != 2u ? far * 0.25f + 4.0f : far * 0.5f + a.side;\n"
@"    if (!told_apart || best > room) { if (a.more == 0u) atomic_fetch_add_explicit(&told[2], 1u, memory_order_relaxed); return; }\n"
@"    if (a.more != 0u) { now.at[i].how = 2u; return; }\n"
@"    atomic_fetch_add_explicit(&told[1], 1u, memory_order_relaxed);\n"
@"    for (int v = 0; v < m.high; v++) for (int h = 0; h < m.wide; h++) {\n"
@"        int k = (m.top + v) * MK_ACROSS + m.left + h;\n"
@"        if ((m.rows[v] >> uint(h) & 1u) != 0u) goes[k] = uchar(i + 1);\n"
@"    }\n"
@"    uint k = atomic_fetch_add_explicit((device atomic_uint *)&going.count, 1u, memory_order_relaxed);\n"
@"    MkGo g = { float(m.left) * a.side, float(m.top) * a.side, float(m.left + m.wide) * a.side, float(m.top + m.high) * a.side, d.x, d.y, uint(i + 1) };\n"
@"    going.at[k] = g;\n"
@"}\n"
#ifndef FG_MARKS_DRAWS
// With `more` two steps follow, for what 5 cannot tell from a mark as a whole: it touches something else, its words change, a ring around it fills, or the edge of the picture cuts it.
// They compare what is in it with what was there before, in cells: 8 x 8 a tile, how much there is in each and how bright.
// 6: the cells of each tile that has something, nothing for the others. Four looks for each, which is every pixel once where a tile is 32 wide; nine where it
// is 44, for a cell is five and a half then.
// Displays in the picture itself may let the world through, and that goes: the lamps behind a dark panel would say that the panel goes with them. So a cell of those is the picture there and the
// world under it, 10 bits for each colour, in four times the room. All three colours: in any two of them some display is not to be told from the world behind it, a green button from grey or yellow
// words from snow, and what is not seen there does not stand there. A tile with no display is the world alone, seen at four places.
@"static uint mk_packed(float3 c) { return uint(clamp(c.x, 0.0f, 1.0f) * 1023 + 0.5f) | uint(clamp(c.y, 0.0f, 1.0f) * 1023 + 0.5f) << 10 | uint(clamp(c.z, 0.0f, 1.0f) * 1023 + 0.5f) << 20; }\n"
@"static float3 mk_unpacked(uint v) { return float3(float(v & 1023u), float(v >> 10 & 1023u), float(v >> 20)) * (1.0f / 1023.0f); }\n"
@"kernel void mk_cells(texture2d<float> plane [[texture(0)]], texture2d<float> under [[texture(2)]], constant MkAsk &a [[buffer(0)]], device const uint *bits [[buffer(5)]],\n"
@"    device ushort *cells [[buffer(8)]], uint2 at [[thread_position_in_grid]]) {\n"
@"    constexpr sampler s(coord::pixel, filter::linear, address::clamp_to_zero);\n"
@"    int x = int(at.x), y = int(at.y);\n"
@"    bool any = (bits[y * 4 + (x >> 5)] >> uint(x & 31) & 1u) != 0u;\n"
@"    device ushort *to = cells + (y * MK_ACROSS + x) * 64;\n"
@"    float cell = a.side / 8.0f;\n"
@"    int looks = a.side > 32.0f ? 3 : 2;\n"
@"    if (a.inside != 0u) {\n"
@"        device uint *both = (device uint *)cells + (y * MK_ACROSS + x) * 128;\n"
@"        float4 bare[4];\n"
@"        for (int k = 0; k < 4 && !any; k++) bare[k] = under.sample(s, (float2(at) + float2(float(k & 1), float(k >> 1)) * 0.5f + 0.25f) * a.side);\n"
@"        for (int i = 0; i < 64; i++) {\n"
@"            float3 is = float3(0.0f), below = float3(0.0f);\n"
@"            for (int k = 0; k < looks * looks && any; k++) {\n"
@"                float2 p = float2(at) * a.side + (float2(float(i & 7), float(i >> 3)) + float2(float(k % looks) + 0.5f, float(k / looks) + 0.5f) * (1.0f / float(looks))) * cell;\n"
@"                float4 c = plane.sample(s, p), u = under.sample(s, p);\n"
@"                is = is + float3(c.r, c.g, c.b); below = below + float3(u.r, u.g, u.b);\n"
@"            }\n"
@"            float by = 1.0f / float(looks * looks);\n"
@"            if (!any) { float4 u = bare[(i >> 5) * 2 + (i >> 2 & 1)]; is = float3(u.r, u.g, u.b); below = is; by = 1.0f; }\n"
@"            both[i * 2] = mk_packed(is * by); both[i * 2 + 1] = mk_packed(below * by);\n"
@"        }\n"
@"        return;\n"
@"    }\n"
@"    for (int i = 0; i < 64; i++) {\n"
@"        float all = 0, light = 0;\n"
@"        for (int k = 0; k < looks * looks && any; k++) {\n"
@"            float2 p = float2(at) * a.side + (float2(float(i & 7), float(i >> 3)) + float2(float(k % looks) + 0.5f, float(k / looks) + 0.5f) * (1.0f / float(looks))) * cell;\n"
@"            float4 c = plane.sample(s, p);\n"
@"            all += c.a; light += c.a * (0.3f * c.r + 0.6f * c.g + 0.1f * c.b);\n"
@"        }\n"
@"        float by = 255.0f / float(looks * looks);\n"
@"        to[i] = ushort(uint(all * by + 0.5f) | uint(light * by + 0.5f) << 8);\n"
@"    }\n"
@"}\n"
@"static float2 mk_cell(device const ushort *of, int x, int y, int down) {\n"
@"    if (x < 0 || y < 0 || x >= MK_ACROSS * 8 || y >= down * 8) return float2(0.0f);\n"
@"    uint v = of[((y >> 3) * MK_ACROSS + (x >> 3)) * 64 + (y & 7) * 8 + (x & 7)];\n"
@"    return float2(float(v & 255u), float(v >> 8)) * (1.0f / 255.0f);\n"
@"}\n"
@"struct MkBoth { float3 is, under; };\n"
@"static MkBoth operator*(MkBoth c, float k) { MkBoth r = { c.is * k, c.under * k }; return r; }\n"
@"static MkBoth operator+(MkBoth p, MkBoth q) { MkBoth r = { p.is + q.is, p.under + q.under }; return r; }\n"
@"static MkBoth mk_cell(device const uint *of, int x, int y, int down) {\n"
@"    MkBoth c = { float3(0.0f), float3(0.0f) };\n"
@"    if (x < 0 || y < 0 || x >= MK_ACROSS * 8 || y >= down * 8) return c;\n"
@"    int at = (((y >> 3) * MK_ACROSS + (x >> 3)) * 64 + (y & 7) * 8 + (x & 7)) * 2;\n"
@"    c.is = mk_unpacked(of[at]); c.under = mk_unpacked(of[at + 1]);\n"
@"    return c;\n"
@"}\n"
@"template <typename T> static auto mk_between(device const T *of, int x, int y, float2 f, int down) {\n"
@"    return (mk_cell(of, x, y, down) * (1 - f.x) + mk_cell(of, x + 1, y, down) * f.x) * (1 - f.y) + (mk_cell(of, x, y + 1, down) * (1 - f.x) + mk_cell(of, x + 1, y + 1, down) * f.x) * f.y;\n"
@"}\n"
@"static float mk_off(float2 p, float2 q) { return abs(p.x - q.x) + abs(p.y - q.y); }\n"
@"static float mk_over(float2 p, float2 q) { return max(p.x - q.x, 0.0f) + max(p.y - q.y, 0.0f); }\n"
// The same for displays in the picture itself. What is seen through one changes by a part of what the world changes by there: all between nothing and that is no difference. Where there is one, it
// counts as well whether there is a display at all.
@"static float mk_past(float d, float world) { return abs(d - clamp(d, min(world, 0.0f), max(world, 0.0f))); }\n"
@"static float mk_apart(MkBoth c) { return max(abs(c.is.x - c.under.x), max(abs(c.is.y - c.under.y), abs(c.is.z - c.under.z))); }\n"
@"static float mk_off(MkBoth p, MkBoth q) {\n"
@"    float o = max(mk_past(p.is.x - q.is.x, p.under.x - q.under.x), max(mk_past(p.is.y - q.is.y, p.under.y - q.under.y), mk_past(p.is.z - q.is.z, p.under.z - q.under.z)));\n"
@"    return o < 0.04f ? 0.0f : o + smoothstep(0.04f, 0.1f, o) * abs(smoothstep(0.05f, 0.15f, mk_apart(p)) - smoothstep(0.05f, 0.15f, mk_apart(q)));\n"
@"}\n"
@"static float mk_over(MkBoth p, MkBoth q) {\n"
@"    return max(mk_apart(p) - mk_apart(q), 0.0f) + max(smoothstep(0.05f, 0.15f, mk_apart(p)) - smoothstep(0.05f, 0.15f, mk_apart(q)), 0.0f);\n"
@"}\n"
@"constant int MK_HELD = (MK_WIDER - 1) * (MK_HIGH - 1);\n"
@"struct MkTold { float stay, go, come, left; ulong still; };\n"
@"template <typename C> static C mk_mixed(C a, C b, C c, C e, float2 f) { return (a * (1 - f.x) + b * f.x) * (1 - f.y) + (c * (1 - f.x) + e * f.x) * f.y; }\n"
// How much of a tile is not what stood there before. It is the same wherever the tile may have come from, so it is looked at once and not again with every try.
@"template <typename T> static float mk_stays_of(device const T *now, device const T *was, int x, int y, int down) {\n"
@"    float stay = 0;\n"
@"    for (int i = 0; i < 64; i++) stay += mk_off(mk_cell(now, x * 8 + (i & 7), y * 8 + (i >> 3), down), mk_cell(was, x * 8 + (i & 7), y * 8 + (i >> 3), down));\n"
@"    return stay;\n"
@"}\n"
@"static float mk_stays(device const ushort *now, device const ushort *was, int x, int y, constant MkAsk &a) {\n"
@"    return a.inside == 0u ? mk_stays_of(now, was, x, y, a.down) : mk_stays_of((device const uint *)now, (device const uint *)was, x, y, a.down);\n"
@"}\n"
// What a try makes of a tile: `stay` less what is not what stood where it came from, or nothing. As soon as that is as much as `stay` the rest of the cells cannot change it. Each cell is one of the
// four around the next place as well, so two of four are read. Where the way leads over the edge of the picture a cell counts for neither, and `stay` is counted anew.
@"template <typename T> static float mk_fit_of(device const T *now, device const T *was, int x, int y, float2 d, int down, float stay) {\n"
@"    int l = int(floor(d.x)), o = int(floor(d.y)), h0 = x * 8, v0 = y * 8, p0 = h0 - l - 1, q0 = v0 - o - 1;\n"
@"    float2 f = (d - float2(float(l), float(o))) * 0.5f, r = float2(1.0f) - f;\n"
@"    bool in = p0 >= 0 && q0 >= 0 && p0 + 8 < MK_ACROSS * 8 && q0 + 8 < down * 8;\n"
@"    if (!in) {\n"
@"        stay = 0;\n"
@"        for (int i = 0; i < 64; i++) {\n"
@"            int h = i & 7, v = i >> 3;\n"
@"            if (p0 + h >= 0 && q0 + v >= 0 && p0 + h + 1 < MK_ACROSS * 8 && q0 + v + 1 < down * 8) stay += mk_off(mk_cell(now, h0 + h, v0 + v, down), mk_cell(was, h0 + h, v0 + v, down));\n"
@"        }\n"
@"    }\n"
@"    float go = 0;\n"
@"    for (int v = 0; v < 8 && go < stay; v++) {\n"
@"        auto a = mk_cell(now, h0, v0 + v, down), c = mk_cell(now, h0, v0 + v + 1, down), s = mk_cell(was, p0, q0 + v, down), u = mk_cell(was, p0, q0 + v + 1, down);\n"
@"        for (int h = 0; h < 8; h++) {\n"
@"            auto b = mk_cell(now, h0 + h + 1, v0 + v, down), e = mk_cell(now, h0 + h + 1, v0 + v + 1, down), w = mk_cell(was, p0 + h + 1, q0 + v, down), z = mk_cell(was, p0 + h + 1, q0 + v + 1, down);\n"
@"            if (in || (p0 + h >= 0 && q0 + v >= 0 && p0 + h + 1 < MK_ACROSS * 8 && q0 + v + 1 < down * 8)) go += mk_off(mk_mixed(a, b, c, e, f), mk_mixed(s, w, u, z, r));\n"
@"            a = b; c = e; s = w; u = z;\n"
@"        }\n"
@"    }\n"
@"    return max(stay - go, 0.0f);\n"
@"}\n"
@"static float mk_fit(device const ushort *now, device const ushort *was, int x, int y, float2 d, float stay, constant MkAsk &a) {\n"
@"    return a.inside == 0u ? mk_fit_of(now, was, x, y, d, a.down, stay) : mk_fit_of((device const uint *)now, (device const uint *)was, x, y, d, a.down, stay);\n"
@"}\n"
// A tile that came `d` cells: how much of it is not what stood there before (`stay`), and not what stood where it came from (`go`); how much came to where it is, and how much left where it
// was. For `go` both pictures are blurred alike by the part of a cell. `still`: the cells that hold what stood there before, and not what would have come.
@"template <typename T> static MkTold mk_tell_of(device const T *now, device const T *was, int x, int y, float2 d, int down) {\n"
@"    MkTold t = { 0, 0, 0, 0, 0ul };\n"
@"    int l = int(floor(d.x)), o = int(floor(d.y));\n"
@"    float2 f = (d - float2(float(l), float(o))) * 0.5f, r = float2(1.0f) - f;\n"
@"    for (int row = 0; row < 8; row++) {\n"
@"        int h = x * 8, v = y * 8 + row, p = h - l - 1, q = v - o - 1;\n"
@"        auto a = mk_cell(now, h, v, down), c = mk_cell(now, h, v + 1, down), s = mk_cell(was, p, q, down), u = mk_cell(was, p, q + 1, down), j = mk_cell(now, p, q, down), k = mk_cell(now, p, q + 1, down);\n"
@"        for (int i = 0; i < 8; i++, h++, p++) {\n"
@"            auto b = mk_cell(now, h + 1, v, down), e = mk_cell(now, h + 1, v + 1, down), w = mk_cell(was, p + 1, q, down), z = mk_cell(was, p + 1, q + 1, down), m = mk_cell(now, p + 1, q, down), n = mk_cell(now, p + 1, q + 1, down);\n"
@"            if (p >= 0 && q >= 0 && p + 1 < MK_ACROSS * 8 && q + 1 < down * 8) {\n"
@"                auto had = mk_cell(was, h, v, down), from = mk_mixed(s, w, u, z, r);\n"
@"                float stay = mk_off(a, had), go = mk_off(mk_mixed(a, b, c, e, f), from);\n"
@"                t.stay += stay; t.go += go;\n"
@"                t.come += mk_over(a, had); t.left += mk_over(from, mk_mixed(j, m, k, n, r));\n"
@"                if (stay < 0.1f && go > 0.25f) t.still |= 1ul << uint(row * 8 + i);\n"
@"            }\n"
@"            a = b; c = e; s = w; u = z; j = m; k = n;\n"
@"        }\n"
@"    }\n"
@"    return t;\n"
@"}\n"
@"static MkTold mk_tell(device const ushort *now, device const ushort *was, int x, int y, float2 d, constant MkAsk &a) {\n"
@"    return a.inside == 0u ? mk_tell_of(now, was, x, y, d, a.down) : mk_tell_of((device const uint *)now, (device const uint *)was, x, y, d, a.down);\n"
@"}\n"
// The eight places around the middle.
@"static float2 mk_place(int k) { int i = k < 4 ? k : k + 1; return float2(float(i % 3 - 1), float(i / 3 - 1)); }\n"
// 7: what of each mark goes with the world. A tile does if what is in it stood that far away before and not here. And as all of them came here, all must have left where they were: a bar that grows
// leaves nothing, and where something only went away nothing has come. A mark that did not go before must go as the world does, and nothing in it may be left that
// neither goes nor stands: some part of a number that counts can always look as if it had come from somewhere.
// A group for each mark, and in it a thread for each tile and try, not for each tile alone: one mark has one group, and that has
// one core of the chip however many there are, so what counts is how long its longest thread is. The sums are taken in the order they always were, by 128, so that nothing comes out differently.
@"kernel void mk_search(constant MkAsk &a [[buffer(0)]], device uchar *goes [[buffer(2)]], device MkMarks &now [[buffer(3)]], device MkGoing &going [[buffer(4)]],\n"
@"    device const uint *bits [[buffer(5)]], device const MkMarks &before [[buffer(6)]], device atomic_uint *told [[buffer(7)]], device const ushort *cells [[buffer(8)]],\n"
@"    device const ushort *was [[buffer(9)]], uint which [[threadgroup_position_in_grid]], uint me [[thread_index_in_threadgroup]], uint all [[threads_per_threadgroup]]) {\n"
// At most 47 x 11 tiles, of which no more than 197 are asked, 8 tries each. 15 KB in all, so that two marks fit into a core of an M1 or M2.
@"    threadgroup float part[MK_HELD * 4], stays[MK_HELD], sums[8];\n"
@"    threadgroup ulong stood[MK_HELD];\n"
@"    threadgroup ushort ask[200];\n"
@"    threadgroup uchar vote[MK_HELD];\n"
@"    threadgroup int asks[1];\n"
@"    if (which >= min(now.count, uint(MK_MOST)) || a.anew != 0u) return;\n"
@"    MkMark m = now.at[which];\n"
@"    if (m.mass <= 0.0f || m.how == 1u) return;\n"
@"    int tiles = m.wide * m.high, threads = int(all), n = 0, went = 0;\n"
@"    bool beside = false;\n"
@"    float cell = a.side / 8.0f;\n"
@"    float2 want[8];\n"
@"    if (m.how == 2u) { want[0] = float2(m.dx, m.dy); n = 1; }\n"
@"    for (int k = -5; k < int(min(before.count, uint(MK_MOST))); k++) for (int e = 0; e < 2; e++) {\n"
@"        float2 d;\n"
@"        if (k < 0) { if (e != 0) continue; d = m.world[k + 5]; }\n"
@"        else {\n"
@"            device const MkMark &q = before.at[k];\n"
@"            d = float2(q.dx, q.dy);\n"
@"            if (e == 0 && q.how == 1u && q.x0 <= m.x1 && q.x1 >= m.x0 && q.y0 <= m.y1 && q.y1 >= m.y0) beside = true;\n"
@"            if (q.how != 2u || q.x0 + d.x > m.x1 || q.x1 + d.x < m.x0 || q.y0 + d.y > m.y1 || q.y1 + d.y < m.y0) continue;\n"
@"            went = 1;\n"
@"            beside = beside || q.beside != 0u;\n"
@"            if (e != 0) d = d - q.world[0] + m.world[0];\n"
@"        }\n"
@"        bool other = length(d) >= 1.0f && n < 8;\n"
@"        for (int i = 0; i < n; i++) other = other && length(d - want[i]) >= 0.5f;\n"
@"        if (other) want[n++] = d;\n"
@"    }\n"
@"    if (n == 0) return;\n"
@"    float2 d = want[0], from = d;\n"
// With one place it can have come from, and that one found by 5, there is nothing to choose.
@"    if (m.how != 2u || n > 1) {\n"
// First what changed in each tile. One in which nothing did counts for nothing in every try.
@"        int every = 1 + tiles / 192;\n"
@"        for (int i = int(me); i < tiles; i += threads) {\n"
@"            stays[i] = mk_has(m, i % m.wide, i / m.wide) ? mk_stays(cells, was, m.left + i % m.wide, m.top + i / m.wide, a) : 0.0f;\n"
@"            vote[i] = uchar((i + i / m.wide) % every == 0);\n"
@"        }\n"
@"        threadgroup_barrier(mem_flags::mem_threadgroup);\n"
@"        if (me == 0u) {\n"
@"            int asked = 0;\n"
@"            float may = 0;\n"
@"            for (int p = 0; p < min(tiles, MK_PIECES); p++) {\n"
@"                float one = 0;\n"
@"                for (int i = p; i < tiles; i += MK_PIECES) {\n"
@"                    if (stays[i] > 1.0f) one += stays[i];\n"
@"                    if (vote[i] != 0 && stays[i] > 0.0f) ask[asked++] = ushort(i);\n"
@"                }\n"
@"                may += one;\n"
@"            }\n"
@"            asks[0] = asked; sums[0] = may;\n"
@"        }\n"
@"        threadgroup_barrier(mem_flags::mem_threadgroup);\n"
// More than 2 has to go below, unless 5 told it as a whole, and no way it could have come makes more of it than what changed: a mark that stands and could not be told is done here.
@"        if (m.how != 2u && sums[0] <= 2.0f) {\n"
@"            if (me == 0u) { atomic_fetch_add_explicit(&told[2], 1u, memory_order_relaxed); now.at[which].how = 0u; }\n"
@"            return;\n"
@"        }\n"
@"        int asked = asks[0];\n"
@"        float most = 0;\n"
@"        for (int round = 0; round < 5 && asked != 0; round++) {\n"
@"            float step = round == 0 ? 0.0f : 8.0f / float(1 << round);\n"
@"            int tries = round == 0 ? n : 8;\n"
@"            float2 mid = d;\n"
@"            for (int w = int(me); w < asked * tries; w += threads) {\n"
@"                int i = ask[w / tries], k = w % tries;\n"
@"                float2 to = round == 0 ? want[k] : mid + mk_place(k) * step;\n"
@"                part[w] = mk_fit(cells, was, m.left + i % m.wide, m.top + i / m.wide, to / cell, stays[i], a);\n"
@"            }\n"
@"            threadgroup_barrier(mem_flags::mem_threadgroup);\n"
@"            for (int k = int(me); k < tries; k += threads) {\n"
@"                float sum = 0, one = 0;\n"
@"                int p = -1;\n"
@"                for (int i = 0; i < asked; i++) {\n"
@"                    int of = ask[i] % MK_PIECES;\n"
@"                    if (of != p) { sum += one; one = 0; p = of; }\n"
@"                    one += part[i * tries + k];\n"
@"                }\n"
@"                sums[k] = sum + one;\n"
@"            }\n"
@"            threadgroup_barrier(mem_flags::mem_threadgroup);\n"
@"            for (int k = 0; k < tries; k++) if (sums[k] > most * (round == 0 && k == 1 && m.how == 2u ? 1.1f : 1.0f)) { most = sums[k]; d = round == 0 ? want[k] : mid + mk_place(k) * step; }\n"
@"            if (round == 0) { from = d; if (m.how == 2u && d.x == want[0].x && d.y == want[0].y) break; }\n"
@"        }\n"
@"    }\n"
// Each tile for itself: 1 it goes, 2 it stands, 3 it is none of the mark's, 0 it cannot be told.
@"    for (int i = int(me); i < tiles; i += threads) {\n"
@"        vote[i] = 3; stood[i] = 0ul;\n"
@"        if (!mk_has(m, i % m.wide, i / m.wide)) continue;\n"
@"        MkTold t = mk_tell(cells, was, m.left + i % m.wide, m.top + i / m.wide, d / cell, a);\n"
@"        vote[i] = t.stay > 1.0f && t.go < 0.6f * t.stay && t.come > 0.2f * t.stay ? 1 : t.go > 1.0f && t.stay < 0.3f * t.go ? 2 : 0;\n"
@"        part[i * 4] = t.stay; part[i * 4 + 1] = t.come; part[i * 4 + 2] = t.left; part[i * 4 + 3] = vote[i] == 2 ? t.go : min(t.stay, t.go);\n"
@"        stood[i] = t.still;\n"
@"    }\n"
@"    threadgroup_barrier(mem_flags::mem_threadgroup);\n"
@"    for (int k = int(me); k < 5; k += threads) {\n"
@"        float sum = 0;\n"
@"        for (int p = 0; p < min(tiles, MK_PIECES); p++) {\n"
@"            float one = 0;\n"
@"            for (int i = p; i < tiles; i += MK_PIECES) if (vote[i] == (k < 3 ? 1 : k == 3 ? 2 : 0)) one += part[i * 4 + min(k, 3)];\n"
@"            sum += one;\n"
@"        }\n"
@"        sums[k] = sum;\n"
@"    }\n"
@"    threadgroup_barrier(mem_flags::mem_threadgroup);\n"
@"    bool is = (m.how == 2u && (a.inside == 0u || (sums[0] + sums[4] > 5.0f && sums[3] <= sums[0] + 0.25f * sums[4]))) || (sums[0] > 2.0f && length(d) >= 0.1875f * a.side && sums[4] <= sums[0] && min(sums[1], sums[2]) >= 0.25f * sums[0] &&\n"
@"        (went != 0 || (sums[3] <= 0.5f * sums[0] && sums[4] <= 0.15f * sums[0] && length(d - from) <= 3.0f)));\n"
@"    if (me == 0u) atomic_fetch_add_explicit(&told[is ? 1 : 2], 1u, memory_order_relaxed);\n"
@"    if (!is && me == 0u) now.at[which].how = 0u;\n"
@"    if (!is) return;\n"
// What fits neither goes with what is around it.
@"    for (int i = int(me); i < tiles; i += threads) if (vote[i] == 2) atomic_fetch_or_explicit((device atomic_uint *)&now.at[which].beside, 1u, memory_order_relaxed);\n"
@"    else if (vote[i] < 2) {\n"
@"        int h = i % m.wide, v = i / m.wide, near = 0;\n"
@"        for (int y = max(v - 2, 0); y <= min(v + 2, m.high - 1); y++) for (int x = max(h - 2, 0); x <= min(h + 2, m.wide - 1); x++) {\n"
@"            uchar o = vote[y * m.wide + x];\n"
@"            near += o == 1 ? 1 : o == 2 ? -1 : 0;\n"
@"        }\n"
@"        if (vote[i] != 1 && near < 0) continue;\n"
@"        int at = (m.top + v) * MK_ACROSS + m.left + h;\n"
// Something that stands may be in the same tile, a dot in the middle of the picture, if it stood here before: its cells stay. Two or fewer are none, and nor is one by itself.
@"        ulong still = beside ? stood[i] : 0ul;\n"
@"        still &= (still << 1 & 0xfefefefefefefefeul) | (still >> 1 & 0x7f7f7f7f7f7f7f7ful) | still << 8 | still >> 8;\n"
@"        still = popcount(still) > 2ul ? still : 0ul;\n"
@"        if (still != 0ul) atomic_fetch_or_explicit((device atomic_uint *)&now.at[which].beside, 1u, memory_order_relaxed);\n"
@"        ((device ulong *)(goes + MK_HOLES))[at] = still;\n"
@"        goes[at] = uchar(which + 1u);\n"
@"        for (int k = 0; k < 8; k++) {\n"
@"            int2 o = int2(m.left + h, m.top + v) + int2(mk_place(k));\n"
@"            if (o.x < 0 || o.y < 0 || o.x >= MK_ACROSS || o.y >= a.down || (bits[o.y * 4 + (o.x >> 5)] >> uint(o.x & 31) & 1u) != 0u) continue;\n"
@"            goes[o.y * MK_ACROSS + o.x] = uchar(which + 1u);\n"
@"            ((device ulong *)(goes + MK_HOLES))[o.y * MK_ACROSS + o.x] = 0ul;\n"
@"        }\n"
@"    }\n"
@"    if (me != 0u) return;\n"
@"    now.at[which].dx = d.x; now.at[which].dy = d.y; now.at[which].how = 2u;\n"
@"    float2 one = clamp(float2(float(m.left - 1), float(m.top - 1)) * a.side, float2(0.0f), a.size), other = clamp(float2(float(m.left + m.wide + 1), float(m.top + m.high + 1)) * a.side, float2(0.0f), a.size);\n"
@"    MkGo g = { one.x, one.y, other.x, other.y, d.x, d.y, which + 1u };\n"
@"    going.at[atomic_fetch_add_explicit((device atomic_uint *)&going.count, 1u, memory_order_relaxed)] = g;\n"
@"}\n"
#endif
// Drawn: first the plane without the marks that go, then each of those by itself, back by its part of the way.
@"static uint mk_goes(device const uchar *goes, constant MkAsk &a, float2 uv) {\n"
@"    int2 t = clamp(int2(uv * a.size / a.side), int2(0), int2(MK_ACROSS - 1, a.down - 1));\n"
@"    int at = t.y * MK_ACROSS + t.x;\n"
@"    uint id = goes[at];\n"
@"    if (a.more == 0u || id == 0u) return id;\n"
@"    int2 c = clamp(int2((uv * a.size - float2(t) * a.side) * 8.0f / a.side), int2(0), int2(7));\n"
@"    return (((device const ulong *)(goes + MK_HOLES))[at] >> uint(c.y * 8 + c.x) & 1ul) != 0ul ? 0u : id;\n"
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
#ifdef FG_MARKS_INSIDE
// The same where the title draws its displays into its picture (fg_show_fragment of fg-guard.h): first the made world with what of them stays, then each mark that goes, over the made world of
// the place where it comes to stand. `to` is that place.
@"fragment float4 mk_inside_rest(V v [[stage_in]], texture2d<float> mid [[texture(0)]], texture2d<float> prev [[texture(1)]], texture2d<float> curr [[texture(2)]],\n"
@"    texture2d<float> whole [[texture(3)]], constant FgShow &s [[buffer(0)]], device const uchar *goes [[buffer(1)]], constant MkAsk &a [[buffer(2)]]) {\n"
@"    float3 m = fg_at(mid, v.uv, s.linear), b = fg_at(curr, v.uv, s.linear);\n"
@"    if (s.guard) m = fg_guarded(m, fg_at(prev, v.uv, s.linear), b);\n"
@"    return float4(mk_goes(goes, a, v.uv) != 0u ? m : fg_laid(m, b, fg_at(whole, v.uv, s.linear)), 1);\n"
@"}\n"
@"struct MkI { float4 position [[position]]; float2 uv, to; uint id [[flat]]; };\n"
@"vertex MkI mk_inside_vertex(uint corner [[vertex_id]], uint i [[instance_id]], device const MkGoing &going [[buffer(0)]], constant MkAsk &a [[buffer(1)]]) {\n"
@"    MkGo g = going.at[i];\n"
@"    float2 p = float2((corner & 1u) != 0u ? g.right : g.left, (corner & 2u) != 0u ? g.bottom : g.top);\n"
@"    MkI v; v.to = (p - float2(g.dx, g.dy) * a.part) / a.size; v.position = float4(v.to.x * 2.0f - 1.0f, 1.0f - v.to.y * 2.0f, 0.0f, 1.0f); v.uv = p / a.size; v.id = g.id; return v;\n"
@"}\n"
@"fragment float4 mk_inside_mark(MkI v [[stage_in]], texture2d<float> mid [[texture(0)]], texture2d<float> prev [[texture(1)]], texture2d<float> curr [[texture(2)]],\n"
@"    texture2d<float> whole [[texture(3)]], constant FgShow &s [[buffer(0)]], device const uchar *goes [[buffer(1)]], constant MkAsk &a [[buffer(2)]]) {\n"
@"    if (mk_goes(goes, a, v.uv) != v.id) return float4(0.0f);\n"
@"    float3 m = fg_at(mid, v.to, s.linear);\n"
@"    if (s.guard) m = fg_guarded(m, fg_at(prev, v.to, s.linear), fg_at(curr, v.to, s.linear));\n"
@"    float3 b = fg_at(curr, v.uv, 1u), w = fg_at(whole, v.uv, 1u), over = abs(w - b);\n"
@"    return float4(fg_laid(m, b, w), smoothstep(0.0f, 0.03f, max(over.r, max(over.g, over.b))));\n"
@"}\n"
#endif
#else
struct mk_ask { float size[2], motion[2], view[2], side, part; uint32_t anew, inside; int32_t down; uint32_t more; };
enum { MK_ACROSS = 120, MK_DOWN = 78 /* at most */, MK_TILES = MK_ACROSS * MK_DOWN, MK_MOST = 64, MK_PIECES = 128, MK_TEAM = 512, MK_HOLES = 9472 /* at least MK_TILES */, MK_FLIGHT = 3, MK_STEPS = 5, MK_ALL = 8 };
static id<MTLComputePipelineState> mk_run[MK_ALL];    // its steps, then those of the search, and what draws; there when fg_snap_made is 2
static id<MTLFunction> mk_draws[6];                   // the rest, a mark's corners, a mark; then the same for displays that are in the picture itself
// `goes` and `going` are what a made picture is drawn by. Over the Neural Engine (fg-neural.h) that may still be under way when the next one is looked for, so they take turns.
static struct { __strong id<MTLBuffer> hint, goes[MK_FLIGHT], going[MK_FLIGHT], bits, told, marks[2], cells[2]; int turn, flight, refused; u64 frame; struct mk_ask ask; } mk;
// The search for what is left (6 and 7), wider marks (mk_wide), and marks among displays that the title draws into its picture. On by itself.
// WINMAC_METALFX_FG_MARKS=1 has it off: what the search costs is what a run with 1 and a run without it differ by, with three or four pictures as well.
static int marks_more(void)
{
    static int on = -1;
    if (on < 0) { const char *e = getenv("WINMAC_METALFX_FG_MARKS"); on = !e || !*e || !strcmp(e, "2"); }
    return on;
}
static void marks_programs(id<MTLLibrary> lib)
{
    static NSString *const step[MK_ALL] = { @"mk_glance", @"mk_tiles", @"mk_marks", @"mk_sums", @"mk_match", @"mk_wide", @"mk_cells", @"mk_search" },
        *const draw[6] = { @"mk_rest_fragment", @"mk_vertex", @"mk_fragment", @"mk_inside_rest", @"mk_inside_vertex", @"mk_inside_mark" };
    const int steps = marks_more() ? MK_ALL : MK_STEPS, draws = marks_more() ? 6 : 3;
    NSError *e = nil;
    int have = 0;
    for (int i = 0; i < steps; i++) {
        id<MTLFunction> f = [lib newFunctionWithName:step[i]];
        mk_run[i] = f ? [device newComputePipelineStateWithFunction:f error:&e] : nil;
        have += mk_run[i] != nil;
    }
    for (int i = 0; i < draws; i++) have += (mk_draws[i] = [lib newFunctionWithName:draw[i]]) != nil;
    mk.refused = have != steps + draws;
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
// unit of it. To be called for every real picture; one left out, and nothing is known of the picture before. `under`: nil, or the displays are in `plane` itself, and this is what it was before them.
static int marks_find(id<MTLCommandBuffer> cb, id<MTLTexture> plane, id<MTLTexture> under, id<MTLTexture> motion, float mx, float my, NSUInteger view_w, NSUInteger view_h, u64 frame, int fresh)
{
    const int more = marks_more();
    if (!marks_on() || mk.refused || !mk_run[(more ? MK_ALL : MK_STEPS) - 1] || (under && (!more || under.width != plane.width || under.height != plane.height)) || !motion || !view_w || !view_h || motion.width < view_w || motion.height < view_h) return 0;
    // An even number of pixels: 32 in 16:9, 16:10 and 20:13, 44 in 21:9. Each look at a mark is where four pixels meet, two pixels from the next. So all of them count, and
    // once, wherever the mark stands. In tiles of 42.7 some counted more than others, and a text that moved seemed to have changed.
    const NSUInteger side = (plane.width + 2 * MK_ACROSS - 1) / (2 * MK_ACROSS) * 2, down = side ? (plane.height + side - 1) / side : 0;
    if (side < 8 || !down || down > MK_DOWN || !(plane.usage & MTLTextureUsageShaderRead)) return 0;
    if (!mk.marks[1]) {
        const MTLResourceOptions own = MTLResourceStorageModePrivate | MTLResourceHazardTrackingModeUntracked, both = MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked;
        mk.hint = [device newBufferWithLength:MK_TILES options:own];
        int missing = 0;
        for (int i = 0; i < MK_FLIGHT; i++) {
            mk.goes[i] = [device newBufferWithLength:more ? MK_HOLES + MK_TILES * 8 : MK_TILES options:own];
            mk.going[i] = [device newBufferWithLength:16 + MK_MOST * 28 options:own];
            missing |= !mk.goes[i] || !mk.going[i];
        }
        mk.bits = [device newBufferWithLength:MK_DOWN * 16 options:own];
        mk.told = [device newBufferWithLength:16 options:both];
        for (int i = 0; i < 2; i++) {
            mk.marks[i] = [device newBufferWithLength:8 + MK_MOST * 216 options:own];
            if (more) mk.cells[i] = [device newBufferWithLength:MK_TILES * 512 options:own];
            missing |= !mk.marks[i] || (more && !mk.cells[i]);
        }
        if (missing || !mk.hint || !mk.bits || !mk.told) { mk.refused = 1; return 0; }
        make_resident(mk.hint); make_resident(mk.bits); make_resident(mk.told); make_resident(mk.marks[0]); make_resident(mk.marks[1]);
        for (int i = 0; i < MK_FLIGHT; i++) { make_resident(mk.goes[i]); make_resident(mk.going[i]); }
        if (more) { make_resident(mk.cells[0]); make_resident(mk.cells[1]); }
        memset(mk.told.contents, 0, 16);
    }
    const int alike = mk.frame && mk.ask.size[0] == plane.width && mk.ask.size[1] == plane.height && mk.ask.inside == (under != nil);
    // Another made picture between the same two: its marks are the ones that were found for the first of them, only drawn by another part of their way. Looked for again, they would have this very picture
    // for the one before, and none would go. The order that found them has to be ahead of this one on its queue.
    if (alike && frame == mk.frame) return 1;
    const int known = alike && !fresh && frame == mk.frame + 1;
    mk.turn ^= 1;
    mk.flight = (mk.flight + 1) % MK_FLIGHT;
    mk.ask = (struct mk_ask){ .size = { plane.width, plane.height }, .motion = { mx * plane.width / view_w, my * plane.height / view_h }, .view = { view_w, view_h },
                              .side = side, .part = 0.5f, .anew = !known, .inside = under != nil, .down = (int32_t)down, .more = more };
    id<MTLComputeCommandEncoder> e = [cb computeCommandEncoder];
    [e waitForFence:fence];
    [e setBytes:&mk.ask length:sizeof mk.ask atIndex:0];
    id<MTLBuffer> const all[9] = { mk.hint, mk.goes[mk.flight], mk.marks[mk.turn], mk.going[mk.flight], mk.bits, mk.marks[mk.turn ^ 1], mk.told, mk.cells[mk.turn], mk.cells[mk.turn ^ 1] };
    for (int i = 0; i < (more ? 9 : 7); i++) [e setBuffer:all[i] offset:0 atIndex:1 + i];
    [e setTexture:plane atIndex:0];
    [e setTexture:motion atIndex:1];
    [e setTexture:under ?: plane atIndex:2];
    // Each step reads what the one before it wrote. The first three have a thread for each tile, the sums a group for each mark, the last a thread for each. The search: again a thread for each tile
    // and a group for each mark.
    static const int usual[] = { 0, 1, 2, 3, 4 }, searching[] = { 0, 1, 5, 3, 4, 6, 7 };
    for (int k = 0; k < (more ? 7 : 5); k++) {
        const int i = more ? searching[k] : usual[k];
        if (k) [e memoryBarrierWithScope:MTLBarrierScopeBuffers];
        [e setComputePipelineState:mk_run[i]];
        if (i == 3 || i == 7) [e dispatchThreadgroups:MTLSizeMake(MK_MOST, 1, 1) threadsPerThreadgroup:MTLSizeMake(MIN(mk_run[i].maxTotalThreadsPerThreadgroup, i == 7 ? MK_TEAM : MK_PIECES), 1, 1)];
        else [e dispatchThreads:i == 4 ? MTLSizeMake(MK_MOST, 1, 1) : MTLSizeMake(MK_ACROSS, down, 1) threadsPerThreadgroup:i == 4 ? MTLSizeMake(32, 1, 1) : MTLSizeMake(8, 4, 1)];
    }
    [e updateFence:fence];
    [e endEncoding];
    mk.frame = frame;
    return 1;
}
// What draws the rest of the plane (0) or a mark (1) into a target of this format, laid over it as overlay_pipeline does. And where the displays are in the picture itself, the picture with the rest
// of them (2) and a mark (3).
static id<MTLRenderPipelineState> marks_program(int which, MTLPixelFormat format)
{
    static struct { MTLPixelFormat format; int tried; __strong id<MTLRenderPipelineState> pso[4]; } have[3];
    static const int corners[4] = { -1, 1, -1, 4 }, colours[4] = { 0, 2, 3, 5 };
    const int first = which & 2;
    int i = 0;
    while (i < 3 && have[i].tried && have[i].format != format) i++;
    if (i == 3) return nil;
    if (!(have[i].tried & 1 << first)) {
        have[i].tried |= 1 << first;
        have[i].format = format;
        MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
        MTLRenderPipelineColorAttachmentDescriptor *c = d.colorAttachments[0];
        c.pixelFormat = format;
        c.sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
        c.destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
        c.sourceAlphaBlendFactor = MTLBlendFactorZero;
        c.destinationAlphaBlendFactor = MTLBlendFactorOne;
        for (int k = first; k < first + 2; k++) {
            NSError *e = nil;
            c.blendingEnabled = k != 2;                     // that one is the picture itself
            d.vertexFunction = corners[k] < 0 ? fg_guard_fn[0] : mk_draws[corners[k]];
            d.fragmentFunction = mk_draws[colours[k]];
            have[i].pso[k] = [device newRenderPipelineStateWithDescriptor:d error:&e];
            if (!have[i].pso[k]) fprintf(stderr, "winmac_metal: a made picture's marks for format %lu: %s\n", (unsigned long)format, e.localizedDescription.UTF8String ?: "not to be had");
        }
    }
    return have[i].pso[first] && have[i].pso[first + 1] ? have[i].pso[which] : nil;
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
// The same for displays that are in the picture itself: draws the made picture with them, in the place of fg_program's. Its textures and its fg_show are set already.
static int marks_draw_inside(id<MTLRenderCommandEncoder> e, MTLPixelFormat format, float part)
{
    id<MTLRenderPipelineState> const rest = marks_program(2, format), one = marks_program(3, format);
    if (!rest || !one) return 0;
    struct mk_ask ask = mk.ask;
    ask.part = part;
    [e setFragmentBuffer:mk.goes[mk.flight] offset:0 atIndex:1];
    [e setFragmentBytes:&ask length:sizeof ask atIndex:2];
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
