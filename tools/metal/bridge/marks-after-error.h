// marks-after-error.h: once the GPU has lost an order and the game goes on, every pass gets a time mark at its begin and at its end. Included by metal-bridge.sh behind m4_pass_profile_on().
//
// The log of a hang says which order hung, not where in it. With the marks it does, but they cost some time in every frame, so they are off, and none of the reports of a hang had them: nobody turns
// something on for a hang that has not come yet. A GPU that has hung once is likely to do it again in the same session, though, and often within seconds. So the first one turns them on, and the next one
// says its place. They are those of WINMAC_M4_PASS_PROFILE=1: one for a pass and none inside it. 2 and 3 part the passes, and that alone can change what hangs.
//
// A pass can have many programs, though. Once the marks have said that the GPU stood in one with up to MK_APART of them, each of these gets a pass of its own wherever it runs, and the error after that names
// the program. That is how WINMAC_M4_PASS_PROFILE=3 does it, for these few alone. They stay so for the rest of the session, whenever there are marks. If the GPU does not stand still there any more because they
// are apart, that is worth to know as well, and the log shows it.
//
// Not on an M3 or M4, which have WINMAC_M4_RAY_START: parting is what makes these stop. At one and the same place of the game an M4 Pro stood still 19 times in 19,773 pictures with a pass for every program and
// once in 11,536 with whole passes. And in the logs of two players an M4 Max and an M4 Pro stood 22 times in a program that this here had parted, 19 of them in the same one: it traces rays, and a program with a
// single group ran right ahead of it, alone in its pass then (8 in ray-start.h says why that may be). Which programs these chips stand in is known by now, and a pass is named as before.
//
// There the marks also end once they have said where the GPU stood, until the game is started again. Of 207 losses in the logs of these chips 191 came while there were marks. A chip that has stopped once does it
// again soon without them too, so that proves nothing. But the marks are of no use to the player, one place a session is enough to know, and what comes behind it shows whether they have a part in it.
//
// WINMAC_M4_MARKS_AFTER_ERROR=<minutes>, 10 without it, 0: never. So long after the last error they end. Where WINMAC_M4_PASS_PROFILE is set already, that holds and nothing here runs.
enum { M4_PROF_OFF = -3 };                          // the place for time marks of an order that was to have none (-1, -2: it was to, m4_prof_acquire)
static int mk_minutes(void)
{
    static int n = -1;
    if (n < 0) { const char *e = getenv("WINMAC_M4_MARKS_AFTER_ERROR"); n = e && e[0] ? atoi(e) : 10; n = n < 0 ? 0 : n > 1440 ? 1440 : n; }
    return n;
}
static _Atomic u64 mk_error;                        // the submission that was lost + 1, until the next one has taken note of it
static u64 mk_until;                                // submit_lock held. 0: off
static int mk_none;                                 // the same. There are no marks to be had on this Mac
static _Atomic int mk_placed;                       // they have said where the GPU stood
enum { MK_APART = 16 };
static u64 mk_program[MK_APART];                    // so many as mk_programs says. There are only ever more of them
static _Atomic int mk_programs;
static os_unfair_lock mk_lock = OS_UNFAIR_LOCK_INIT;                    // for whoever adds some
static int mk_apart(u64 program)
{
    const int n = atomic_load_explicit(&mk_programs, memory_order_acquire);
    for (int i = 0; i < n; i++) if (mk_program[i] == program) return program != 0;
    return 0;
}
static int mk_whole(void)                           // passes stay whole on this chip
{
    static int is = -1;
    if (is < 0) { const char *e = getenv("WINMAC_M4_RAY_START"); is = e && atoi(e) > 0; }
    return is;
}
// On a handler's thread: the GPU stood still in a pass with these programs, 0 for one of our own. Returns how many of them get a pass of their own from now on that had none before, -1: they would, but this chip has
// whole passes.
static int mk_stood(const u64 *program, int n)
{
    const int set = m4_pass_profile_on();
    if (n < 2 || n > MK_APART || set > 1 || (set ? m4_prof_log() : !mk_minutes())) return 0;      // with "hanglog on" as well, but not where somebody measures
    if (mk_whole()) return -1;
    os_unfair_lock_lock(&mk_lock);
    const int had = atomic_load_explicit(&mk_programs, memory_order_relaxed);
    int have = had, more = 0;
    for (int i = 0; i < n; i++) more += program[i] && !mk_apart(program[i]);
    for (int i = 0; i < n && had + more <= MK_APART; i++) {
        if (!program[i] || mk_apart(program[i])) continue;
        mk_program[have] = program[i];
        atomic_store_explicit(&mk_programs, ++have, memory_order_release);
    }
    os_unfair_lock_unlock(&mk_lock);
    return have - had;
}
// On a handler's thread.
static void mk_lost(u64 submission) { atomic_store_explicit(&mk_error, submission + 1, memory_order_relaxed); }
// How the passes of the submission that is being made are measured, as WINMAC_M4_PASS_PROFILE says it. submit_lock held.
static int mk_now(u64 now)
{
    const int set = m4_pass_profile_on();
    if (set || mk_none || !mk_minutes()) return set == 1 && atomic_load_explicit(&mk_programs, memory_order_relaxed) ? 3 : set;
    if (atomic_load_explicit(&mk_placed, memory_order_relaxed) && mk_whole()) {
        if (mk_until) fprintf(stderr, "winmac_metal: the time marks have said where the GPU stood, so the passes get no more of them until the game is started again (WINMAC_M4_MARKS_AFTER_ERROR)\n");
        mk_until = 0;
        return 0;
    }
    if (!mk_until && !atomic_load_explicit(&mk_error, memory_order_relaxed)) return 0;
    const u64 lost = atomic_exchange_explicit(&mk_error, 0, memory_order_relaxed);
    if (lost) {
        if (!mk_until) fprintf(stderr, "winmac_metal: submission %llu was lost: from here on every pass gets a time mark at its begin and at its end, so that the next error can say where it was. They cost some "
                                       "time, so they end %d minutes after the last error (WINMAC_M4_MARKS_AFTER_ERROR)\n", (unsigned long long)(lost - 1), mk_minutes());
        mk_until = now + (u64)mk_minutes() * 60000000000ull;
    } else if (now >= mk_until) {
        mk_until = 0;
        fprintf(stderr, "winmac_metal: %d minutes without another error: the passes get no more time marks (WINMAC_M4_MARKS_AFTER_ERROR)\n", mk_minutes());
    }
    return !mk_until ? 0 : atomic_load_explicit(&mk_programs, memory_order_relaxed) ? 3 : 1;
}
// Metal gave out no memory for them. submit_lock held.
static void mk_without(void)
{
    mk_none = 1;
    mk_until = 0;
    fprintf(stderr, "winmac_metal: there is no memory for time marks to be had, so the passes get none, and nobody asks again (WINMAC_M4_MARKS_AFTER_ERROR)\n");
}
