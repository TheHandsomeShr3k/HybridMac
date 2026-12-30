// SPDX-License-Identifier: GPL-3.0-or-later
// More than one made picture ahead of a real one (WINMAC_FG_PICTURES=3 or 4). Included by metal-bridge.sh ahead of present().
//
// AMD Redstone's networks make the one in the middle, as ever. The ones at other times come out of that and the two real ones, on the graphics chip (redstone-between.h), behind its last step and in the same
// order: the third act where the Neural Engine calculates, the one order of the chip where it does not. The plan (plan_row) is made first. It says how many there are, when each shows, and with that how
// far each is between the two real ones; one that nobody would see is not made at all.
//
// With three pictures for each of the title's the two are at a third and at two thirds, and the middle is calculated and not shown.
//
// With WINMAC_FG_QUICK=1, where the Neural Engine calculates, the first of them does without the networks (rb_first, FGPair.quick): it is made and drawn right behind the first act, in the title's own queue, and is on
// the screen while they run. All the others follow sooner with it, for the plan need not leave room for the networks ahead of the first one. The chip's own way has all of it in one order, so there it would be no sooner.
//
// Where two pictures fill the screen a row can be of one, or of none (FGPlan.any): the one in the middle, wherever the plan has it. A row of none is calculated all the same, for the networks go on from it.
#pragma once

struct fg_row {
    FGPair *pair;                                   // its at[] and part[] are for `made`, in that order: one that cannot be made goes from there as well
    __unsafe_unretained NSArray<id<CAMetalDrawable>> *onto;             // something to draw to for each, and perhaps more than there are
    __strong NSMutableArray<id<CAMetalDrawable>> *made;                 // those that are drawn
};
static __strong id<MTLTexture> fr_out[2];           // the ones beside the middle: the first of a row, and one behind it. Like rs_out, and only one order at a time has them
static u64 fr_is[2][4];
static int fr_failed;                               // so many times in a row there was nothing. Under submit_lock

// What those are made in. Ahead of the commit of the list of memory. `more`: for so many of them there is something to draw to. 0: there is no row.
static int fr_ready(MTLPixelFormat format, NSUInteger w, NSUInteger h, int more, NSMutableArray *keep)
{
    if (fg_pictures() < 3 || !fl_on() || fg_between < 0) return more == 1;
    fg_between = rb_ready(format, w, h) > 0;
    static int said;
    if (fg_between && !said++) fprintf(stderr, "winmac_metal: up to %d pictures for each of the title's, where the screen has room for them (WINMAC_FG_PICTURES)\n", fg_pictures());
    if (!fg_between || more < 2) return more == 1;
    for (int i = 0; i < 2; i++)
        if (!mfx_ensure_private_tex(&fr_out[i], &fr_is[i][0], &fr_is[i][1], &fr_is[i][2], &fr_is[i][3], w, h, format, MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite, keep)) return 0;
    return 1;
}
// The first one of a row, without the networks, into `cb` behind the first act. `over`: as fg_draw. 0: there is none, and it is out of the row.
static int fr_first(id<MTLCommandBuffer> cb, struct redstone_ahead *way, const struct fg_sheet *sheet, struct fg_row *row, NSMutableArray *keep, hdr_after *over)
{
    struct fg_sheet s = *sheet;
    FGPair *const p = row->pair;
    s.t = (float)p->part[0];
    s.made = fr_out[0];
    row->made = [NSMutableArray new];
    p->quick = s.made && rb_first(cb, way, s.t, s.before, s.now, s.made, s.fence);
    fr_failed = p->quick ? 0 : fr_failed + 1;
    if (!p->quick) {
        p->n--;
        for (int i = 0; i < p->n; i++) { p->at[i] = p->at[i + 1]; p->part[i] = p->part[i + 1]; }
        return 0;
    }
    id<CAMetalDrawable> const to = row->onto[0];
    s.target = to.texture;
    *over = fg_draw(cb, &s, keep);
    [row->made addObject:to];
    return 1;
}
// Makes and draws them all, `sheet` being that of the one in the middle. `cb` has the last step of that one behind it. Under submit_lock. As fg_draw, for all of them.
static hdr_after fr_draw(id<MTLCommandBuffer> cb, struct redstone_ahead *way, const struct fg_sheet *sheet, struct fg_row *row, NSMutableArray *keep)
{
    struct fg_sheet s = *sheet;
    FGPair *const p = row->pair;
    if (s.marks < 0) s.marks = fg_marks(cb, &s);    // once, for they are told from the ones of the picture before
    if (!p->quick) row->made = [NSMutableArray new];
    hdr_after over = nil;
    int n = p->quick, out = p->quick;               // the first one is drawn already
    for (int i = n; i < p->n; i++) {
        s.t = (float)p->part[i];
        s.made = sheet->made;
        if (p->many < 2 || (fabs(p->part[i] - 0.5) > 1e-6 && out > 1 && fabs(p->part[i] - 0.5) < 0.2)) s.t = 0.5f;      // both places are taken: then the one in the middle, a little beside its time
        else if (fabs(p->part[i] - 0.5) > 1e-6) {
            s.made = out < 2 ? fr_out[out++] : nil;
            const int good = s.made && rb_make(cb, way, s.t, s.before, s.now, sheet->made, s.made, s.fence);
            fr_failed = good ? 0 : fr_failed + 1;
            if (!good) continue;                    // nobody sees that one, and all else goes on
        }
        id<CAMetalDrawable> const to = row->onto[(NSUInteger)i];
        s.target = to.texture;
        const hdr_after one = fg_draw(cb, &s, keep), before = over;
        over = one && before ? ^(double from, double end, NSError *e) { before(from, end, e); one(from, end, e); } : one ?: before;
        [row->made addObject:to];
        p->at[n] = p->at[i];
        p->part[n++] = s.t;
    }
    p->n = n;
    p->made = n ? p->at[0] : p->real;
    if (fr_failed >= 6) fg_between = -1;            // three real ones in a row: that is not going to change
    return over;
}
// When the window is asked to show them (`made_at`) and the real one behind them, none ahead of the one before it; and until when each made one has to be there. Returns the last of those times.
static double fr_times(const FGPair *pair, NSArray<id<CAMetalDrawable>> *made, double *made_at, double *real_at)
{
    os_unfair_lock_lock(&spacing_lock);
    const double least = fg_plan.least;
    double lasts[PLAN_MOST + 1];
    for (int i = 0; i < pair->n; i++) lasts[i] = plan_last(&fg_plan, i + 1 < pair->n ? pair->at[i + 1] : pair->real);
    const double last = plan_last(&fg_plan, pair->real) + (pair->n ? 0 : least);        // with none of them to show the real one has the screen for itself
    os_unfair_lock_unlock(&spacing_lock);
    double at = 0;
    for (int i = 0; i < pair->n; i++) {
        const double ask = plan_ask(pair, pair->at[i]);
        made_at[i] = at = i ? fmax(ask, at + 0.7 * least) : fn_after(ask, 0.7 * least);
        if (fl_is(made[(NSUInteger)i])) ((WinMacLate *)(id)made[(NSUInteger)i])->last = lasts[i];
    }
    *real_at = pair->n ? fmax(plan_ask(pair, pair->real), at + 0.7 * least) : fn_after(plan_ask(pair, pair->real), 0.7 * least);
    return last;
}
// The first of a row that goes over the Neural Engine is done with `cb`, long before the others: it goes to the window with that, and has its line for the launcher then. Ahead of the commit.
static void fr_goes(id<MTLCommandBuffer> cb, id<CAMetalDrawable> d, double at, u64 picture)
{
    fl_drawn_by(d, cb);
    fl_show(cb, d, at, 0);
    const u64 sent = now_ns();
    [cb addCompletedHandler:^(id<MTLCommandBuffer> done) { WM_X86_ORDER
        const double from = done.GPUStartTime, to = done.GPUEndTime;
        if (done.status == MTLCommandBufferStatusCompleted && to > from && to <= ((WinMacLate *)(id)d)->last)
            fprintf(stderr, "GPUCLOCK g %llu %llu %llu %llu %llu 1\n", (unsigned long long)picture, (unsigned long long)sent, (unsigned long long)(to * 1e9), (unsigned long long)(to * 1e9), (unsigned long long)now_ns());
    }];
}
// For the launcher every made picture has a line of its own, and one order drew all of these: the others get one that says it took no time, at its end. Those that come too late for the window have none.
static void fr_counts(NSArray<id<CAMetalDrawable>> *made, u64 picture, u64 sent, double from, double to)
{
    int in_time = 0;
    for (id<CAMetalDrawable> d in made) in_time += fl_counts(d) && to <= ((WinMacLate *)(id)d)->last;
    for (int i = 1; i < in_time && from > 0 && to >= from; i++)
        fprintf(stderr, "GPUCLOCK g %llu %llu %llu %llu %llu 1\n", (unsigned long long)picture, (unsigned long long)sent, (unsigned long long)(to * 1e9), (unsigned long long)(to * 1e9), (unsigned long long)now_ns());
}
