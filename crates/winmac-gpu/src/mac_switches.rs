//! The Mac line's translation switches (`winmac_shader::emit::Options`,
//! `lower::mac` there): read once from the environment, and part of the
//! shader cache key ([`key`], used by `shader_cache`), so translations made
//! with and without one never mix. The rules are here, outside the
//! Windows-only shader cache, so that their tests run on any host.

#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::OnceLock;

/// Whether pixel programs that ask for the depth test before the shader
/// get DXIL's early depth-stencil flag
/// (`winmac_shader::emit::Options::early_depth`): by default under Wine
/// (`wine`), where the title's see-through pre-pass is the cost of a frame
/// and hidden fragments ran it. `WINMAC_EARLY_DEPTH=0` or `1` overrides.
pub(crate) fn early_depth(wine: bool) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_EARLY_DEPTH").ok().as_deref(), wine);
        tracing::info!(
            on,
            "WINMAC_EARLY_DEPTH: pixel programs that ask for the depth test first get the early depth-stencil flag"
        );
        on
    })
}

/// Which lanes stay out of the lock loop of a 64-bit image atomic
/// (`winmac_shader::emit::Options::atomic_lock_helpers` and
/// `atomic_lock_keys`; they act only where atomic locks are on): by default
/// under Wine (`wine`) both the helper lanes of pixel programs and the lanes
/// whose `umax` key is below the texel's. `WINMAC_ATOMIC_LOCK_WRITERS=0`:
/// every lane takes the lock, as before; `helpers`: only helper lanes stay
/// out; `1`: both, anywhere.
pub(crate) fn lock_writers(wine: bool) -> [bool; 2] {
    static ON: OnceLock<[bool; 2]> = OnceLock::new();
    *ON.get_or_init(|| {
        let value = std::env::var("WINMAC_ATOMIC_LOCK_WRITERS").ok();
        let [helpers, keys] = writers(value.as_deref(), wine);
        tracing::info!(
            helpers,
            keys,
            "WINMAC_ATOMIC_LOCK_WRITERS: lanes that cannot change the texel stay out of the lock loop of 64-bit image atomics"
        );
        [helpers, keys]
    })
}

/// Which parts of the quicker heap sync are on (`crate::descriptor::sync_heaps`
/// makes 25,000 to 40,000 host descriptor slots again in a world frame, on
/// the submitting thread): the heap census in hash maps
/// (`crate::census_maps`), and buffer shader views made from one lookup
/// (`crate::descriptor::host`, "quick"). By default both under Wine (`wine`
/// says whether; asked once), where a frame's CPU part is the cost.
/// `WINMAC_QUICK_SYNC=0`: neither, as before; `maps` or `views`: that part
/// alone; `1`: both, anywhere. Neither changes what a slot shows.
///
/// mac: `WINMAC_AB=WINMAC_QUICK_SYNC` (`crate::ab`) flips the views part
/// only (read once a heap sync pass); the maps are how a census is made.
pub(crate) fn quick_sync(wine: impl Fn() -> bool) -> [bool; 2] {
    static ON: OnceLock<[bool; 2]> = OnceLock::new();
    let [maps, views] = *ON.get_or_init(|| {
        let value = std::env::var("WINMAC_QUICK_SYNC").ok();
        let [maps, views] = quick(value.as_deref(), wine());
        tracing::info!(
            maps,
            views,
            "WINMAC_QUICK_SYNC: the heap census in hash maps, buffer shader views of a heap sync made from one lookup"
        );
        [maps, views]
    });
    [maps, crate::ab::flag("WINMAC_QUICK_SYNC", views, |v| quick(Some(v), wine())[1])]
}

/// [`quick_sync`]'s rule: census maps, views.
fn quick(value: Option<&str>, default: bool) -> [bool; 2] {
    match value {
        Some("maps") => [true, false],
        Some("views") => [false, true],
        value => [setting(value, default); 2],
    }
}

/// Whether a compute group of one console wave that shares LDS in a way
/// barriers at its common blocks cannot order by themselves gets the finer
/// order of `winmac_shader::emit::lower::lds_order`
/// (`winmac_shader::emit::Options::lds_order`,
/// "Shared LDS"): only with `WINMAC_HALVES_LDS_ORDER=1`. Exact where it
/// applies; a program it cannot order stays refused, or runs unsynced with
/// `WINMAC_HALVES_SHARED_LDS=1`.
pub(crate) fn lds_order() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_LDS_ORDER").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_HALVES_LDS_ORDER=1: one-wave64 groups that share LDS get group barriers where every lane runs, when that orders the LDS exactly"
            );
        }
        on
    })
}

/// Whether a lane read across the two 32-lane halves of a console wave64,
/// in a block every lane runs once, is handed over through group-shared
/// memory at a group barrier (`winmac_shader::emit::lower::exchange`,
/// `winmac_shader::emit::Options::halves_exchange`;
/// `notes/ray-tracing-plan.md`): only with `WINMAC_HALVES_EXCHANGE=1`.
/// Exact where it applies; a read it does not cover stays refused, or is
/// answered by the reader's half with `WINMAC_HALVES_LOCAL=1`.
pub(crate) fn exchange() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_EXCHANGE").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_HALVES_EXCHANGE=1: lane reads across 32-lane halves are handed over through group-shared memory where every lane runs"
            );
        }
        on
    })
}

/// Whether, in a program in halves with half-local reads
/// (`WINMAC_HALVES_LOCAL=1`), a read across the halves is handed over as
/// where every lane of the group runs together
/// (`winmac_shader::emit::Options::halves_across`) before it is answered
/// from the reader's own half: only with `WINMAC_HALVES_ACROSS=1`. This
/// line's own exchange (`WINMAC_HALVES_EXCHANGE=1`) still comes first.
/// Unset, a translation with half-local reads is what it was before that
/// hand-over was merged; without half-local reads the hand-over is always
/// made, where the read would otherwise be refused.
pub(crate) fn across() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_ACROSS").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_HALVES_ACROSS=1: reads across 32-lane halves are handed over as where every lane of the group runs together, before half-local reads answer them"
            );
        }
        on
    })
}

/// Whether a compute group of one console wave that shares LDS across the
/// rounds of a loop, with lanes that leave the program before it, gets
/// group barriers where every thread that has not ended meets
/// (`winmac_shader::emit::lower::lds_rounds`,
/// `winmac_shader::emit::Options::lds_rounds`,
/// "HairOnly, 27 November"): only with `WINMAC_HALVES_LDS_ROUNDS=1`. The
/// title's hair shadow masks then no longer race
/// between the halves. Exact for the LDS where it applies; a program it
/// does not order stays as it was (refused, or raced with
/// `WINMAC_HALVES_SHARED_LDS=1`). It rests on a thread that has ended not
/// holding up a group barrier, measured on D3DMetal.
pub(crate) fn lds_rounds() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_LDS_ROUNDS").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_HALVES_LDS_ROUNDS=1: one-wave64 groups that share LDS across loop rounds get group barriers where every thread that has not ended meets, when that orders the LDS exactly"
            );
        }
        on
    })
}

/// Whether a wave64 compute program of more than 32 threads that
/// loads a UAV after a UAV store with no group barrier between gets group
/// barriers where every lane of the group runs together
/// (`winmac_shader::emit::Options::halves_order`): only with
/// `WINMAC_HALVES_ORDER=1`. The console wave's lockstep orders such a load
/// after another lane's store; two 32-lane host waves do not. The programs
/// that have it are logged at translation either way ("UAV order across
/// 32-lane halves").
pub(crate) fn halves_order() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_ORDER").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_HALVES_ORDER=1: wave64 compute programs that load a UAV after another lane's store get group barriers where every lane runs together"
            );
        }
        on
    })
}

/// Whether the float lowering leaves out what a known operand makes
/// unnecessary (`winmac_shader::emit::Options::fast_math`): the signed-zero
/// fix-up of a minimum or maximum of one value twice or with a constant that
/// is no zero, the flush of the other operand where that constant beats every
/// denormal, and the zero tests of a legacy multiply with a constant, of a
/// square, or of a positive constant times a value converted from an integer.
/// Only with `WINMAC_FAST_MATH=1`. The same results, bit for bit.
pub(crate) fn fast_math() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_FAST_MATH").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_FAST_MATH=1: minimum, maximum and legacy multiply leave out the fix-ups a known operand makes unnecessary"
            );
        }
        on
    })
}

/// The fused pair exchange: whether, with `WINMAC_HALVES_WHOLE_WAVE=1`, a
/// first-lane read under a narrowed EXEC is handed over across the 32-lane
/// halves at one group barrier, each half's ballot and its own first lane's
/// value together, instead of two (`winmac_shader::emit::Options::halves_fast_first`).
/// Only with `WINMAC_HALVES_FAST_FIRST=1`. The same value.
pub(crate) fn fast_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_FAST_FIRST").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_HALVES_FAST_FIRST=1: a first-lane read under a narrowed EXEC is handed over across the halves at one barrier"
            );
        }
        on
    })
}

/// Whether, in a wave64 program run as two 32-lane
/// halves, the cross-lane ops that stay within a half read EXEC from a ballot
/// made where EXEC is written instead of inside the branch that uses it
/// (`winmac_shader::emit::Options::halves_exec_ballot`). Only with
/// `WINMAC_HALVES_EXEC_BALLOT=1`.
pub(crate) fn exec_ballot() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_EXEC_BALLOT").ok().as_deref(), false);
        if on {
            tracing::info!("WINMAC_HALVES_EXEC_BALLOT=1: within a half, EXEC is balloted where it is written, not in the branch that uses it");
        }
        on
    })
}

/// Whether the console's flush of 32-bit denormals is left out where the
/// value cannot be one (`winmac_shader::emit::Options::fast_flush`): the
/// result of a minimum, maximum or median, after an output modifier, a
/// flushed value clamped, a converted integer, a constant. Only with
/// `WINMAC_FAST_FLUSH=1`. The same results, bit for bit.
pub(crate) fn fast_flush() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_FAST_FLUSH").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_FAST_FLUSH=1: values that cannot be denormals are not flushed again"
            );
        }
        on
    })
}

/// Whether the analysis of values one per console wave in halves leaves out three
/// lane-dependent inputs (`v_div_fmas`'s VCC, the inline sources 251-254
/// and attributes, a MAC's accumulator and `v_swap_b32`'s other side;
/// `winmac_shader::emit::Options::halves_uniform_strict`): only with
/// `WINMAC_HALVES_UNIFORM_STRICT=1`. More conservative only: a first-lane
/// read of such a value is handed over across the halves, or the program
/// refused, where it was kept as the host wave's first lane before.
pub(crate) fn uniform_strict() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_UNIFORM_STRICT").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_HALVES_UNIFORM_STRICT=1: in halves, VCC of v_div_fmas, inline sources 251-254, attributes and implicit MAC/swap reads are not one value per console wave"
            );
        }
        on
    })
}

/// Whether the halves' walk also opens regions holding whole-wave code, and
/// a first-lane read under a narrowed EXEC is handed over across the halves
/// (`winmac_shader::emit::Options::halves_whole_wave`):
/// only with `WINMAC_HALVES_WHOLE_WAVE=1`, and only where
/// `WINMAC_HALVES_EXCHANGE=1` and `WINMAC_HALVES_WALK=1` are on. The
/// title's ray bin offsets and shader bin offsets then count over the
/// whole console wave instead of each half alone, and one-wave groups whose
/// LDS raced between the halves behind an early-out or `if` (the ray
/// budgeting, the ray pre-passes, particle emitters, reductions) get
/// barriers instead.
/// Exact where it applies; a program it does not make exact stays as it was.
pub(crate) fn whole_wave() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_WHOLE_WAVE").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_HALVES_WHOLE_WAVE=1: the halves' walk opens regions with whole-wave code, and first-lane reads under a narrowed EXEC are handed over, where that is exact"
            );
        }
        on
    })
}

/// One-wave lockstep read-only scalar load exemption (`WINMAC_LOCKSTEP_RO`,
/// `winmac_shader::emit::Options::halves_lockstep_ro`):
/// `0` (default): off, byte-identical baseline;
/// `1` (`1`/`cbv`/`strict`): exempt strictly immutable `Fields::Smem` loads
///   (`CODE`, `USER_DATA`, descriptor metadata, and non-coherent `ResourceType::Cbv`);
/// `2` (`2`/`srv-safe`): mode `1` plus non-coherent `ResourceType::Srv` /
///   heap-direct constants when the shader has no raw-pointer stores/atomics
///   and no UAV write targeting the same descriptor;
/// `3` (`3`/`srv`, recommended): spill-guarded mode `1` plus non-coherent
///   `ResourceType::Srv` / heap-direct constants when no UAV write targets the
///   same descriptor, skipping giant high-spill 64-thread shaders;
/// `4` (`4`/`srv-all`): unguarded mode `3` for A/B testing.
pub(crate) fn lockstep_ro() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = lockstep_ro_from(std::env::var("WINMAC_LOCKSTEP_RO").ok().as_deref());
        if mode != 0 {
            tracing::info!(mode, "WINMAC_LOCKSTEP_RO: exempting read-only scalar loads from one-wave lockstep LaneZero barriers");
        }
        mode
    })
}

fn lockstep_ro_from(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1" | "cbv" | "strict") => 1,
        Some("2" | "srv-safe") => 2,
        Some("3" | "srv") => 3,
        Some("4" | "srv-all") => 4,
        _ => 0,
    }
}

/// Whether the program `container` keeps the LDS part of
/// `WINMAC_HALVES_WHOLE_WAVE=1` (the walk opening the code round unsynced
/// one-wave LDS, which barriers then order):
/// `WINMAC_HALVES_WHOLE_WAVE_LDS` unset or empty is every program (as
/// before the list came), `0` none, a comma list of 16-digit shader hashes
/// those programs only. The list to test (28 November) is the ray chain,
/// the ray budgeting and the six ray pre-passes: runs
/// with the whole part showed a growing GPU cost in three of five boat
/// runs. Its default is the title profile's `[shaders]`
/// (`crate::title_defaults`).
pub(crate) fn whole_wave_lds_for(container: &[u8]) -> bool {
    match whole_wave_lds_rule() {
        None => true,
        Some(only) => only.contains(&blake3::hash(container).to_hex()[..16].to_owned()),
    }
}

fn whole_wave_lds_rule() -> &'static Option<Vec<String>> {
    static RULE: OnceLock<Option<Vec<String>>> = OnceLock::new();
    RULE.get_or_init(|| {
        let rule = whole_wave_lds(crate::title_defaults::switch("WINMAC_HALVES_WHOLE_WAVE_LDS").as_deref());
        if let Some(only) = &rule {
            tracing::info!(
                programs = ?only,
                "WINMAC_HALVES_WHOLE_WAVE_LDS: the whole-wave walk orders one-wave LDS in these programs only"
            );
        }
        rule
    })
}

/// `WINMAC_HALVES_WHOLE_WAVE_LDS`'s rule: `None` is every program (unset,
/// empty or unreadable: today's behaviour), `Some` the programs listed
/// (`0`: none).
fn whole_wave_lds(value: Option<&str>) -> Option<Vec<String>> {
    let value = value.unwrap_or_default().trim();
    if value.is_empty() {
        return None;
    }
    if value == "0" {
        return Some(Vec::new());
    }
    let hashes: Vec<String> = value.split(',').map(|h| h.trim().to_ascii_lowercase()).collect();
    hashes
        .iter()
        .all(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(hashes)
}

/// Whether typed buffer views whose start is off Metal's 16-byte grid get
/// native entries, their shaders adding the view's gap to every typed index
/// (`winmac_shader::emit::Options::typed_gap`): `WINMAC_METAL_TYPED_FOLD=1`
/// with `WINMAC_METAL_TYPED=1`. Off by default.
pub(crate) fn typed_gap() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_TYPED") && crate::switch::on("WINMAC_METAL_TYPED_FOLD"))
}

/// Whether a size query on a writable image asks for level 0 in every
/// program (`winmac_shader::emit::Options::uav_size_level0`): only with
/// `WINMAC_UAV_SIZE_LEVEL0=1`. D3DMetal answers the undefined level DXC
/// writes with a size of 0 (measured: `uav_size_tests` in `winmac-shader`),
/// so the title's 35 programs that compute with such a size are wrong
/// without it. Off by default until the picture with
/// it is checked. A list of shader hashes instead of `1` turns it on for
/// those programs only ([`uav_size_level0_for`]).
pub(crate) fn uav_size_level0() -> bool {
    uav_size_rule().0
}

/// Whether the program in `container` gets the level-0 size query: with
/// `WINMAC_UAV_SIZE_LEVEL0=1`, or when the variable lists its hash (16
/// digits, as `shader translated` lines print it; several with commas), to
/// try the change on one program at a time.
pub(crate) fn uav_size_level0_for(container: &[u8]) -> bool {
    let (all, only) = uav_size_rule();
    *all || (!only.is_empty() && only.contains(&blake3::hash(container).to_hex()[..16].to_owned()))
}

fn uav_size_rule() -> &'static (bool, Vec<String>) {
    static RULE: OnceLock<(bool, Vec<String>)> = OnceLock::new();
    RULE.get_or_init(|| {
        let rule = uav_size(crate::title_defaults::switch("WINMAC_UAV_SIZE_LEVEL0").as_deref());
        if rule.0 {
            tracing::info!("WINMAC_UAV_SIZE_LEVEL0=1: size queries on writable images ask for level 0");
        } else if !rule.1.is_empty() {
            tracing::info!(
                programs = ?rule.1,
                "WINMAC_UAV_SIZE_LEVEL0: size queries on writable images ask for level 0 in these programs only"
            );
        }
        rule
    })
}

/// `WINMAC_UAV_SIZE_LEVEL0`'s rule: `1` is every program; a list of
/// 16-digit shader hashes is those programs; anything else is off.
fn uav_size(value: Option<&str>) -> (bool, Vec<String>) {
    let value = value.unwrap_or_default().trim();
    if value == "1" {
        return (true, Vec::new());
    }
    let hashes: Vec<String> = value.split(',').map(|h| h.trim().to_ascii_lowercase()).collect();
    if hashes.iter().all(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit())) {
        (false, hashes)
    } else {
        (false, Vec::new())
    }
}

/// Whether a console wave64 program whose hand-overs across the halves
/// sit in code only some lanes run is translated with those skips left
/// out, every lane walking the skipped code with its EXEC bit clear
/// (`winmac_shader::emit::walk`, `winmac_shader::emit::Options::halves_walk`;
/// `notes/ray-tracing-plan.md`, "Tiled sun-shadow programs"): only with
/// `WINMAC_HALVES_WALK=1`, and only together with
/// `WINMAC_HALVES_EXCHANGE=1` (alone it changes nothing, and is then left
/// out of the cache key too). Exact where it applies; a program it does
/// not make exact is translated as without it.
pub(crate) fn walk() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_HALVES_WALK").ok().as_deref(), false);
        if on && exchange() {
            tracing::info!(
                "WINMAC_HALVES_WALK=1: every lane walks the skips around a hand-over across 32-lane halves, where that makes the program exact"
            );
        } else if on {
            tracing::warn!("WINMAC_HALVES_WALK=1 does nothing without WINMAC_HALVES_EXCHANGE=1");
        }
        on && exchange()
    })
}

/// Whether a title copy recorded in a list keeps its order with the
/// commands before it that read what it changes, and the longest read
/// range looked at: only with `WINMAC_COPY_ORDER=split` (every range) or
/// `split:<bytes>` (ranges of at most so many bytes).
///
/// On the console a list's copies (`CopyBufferRegion`, buffer
/// `CopyResource`, `CopyMemoryToMemoryX`) and its draws and dispatches run
/// in their order. Here every copy of a host submission is done on the CPU
/// before its first GPU command, into the one host copy of each buffer, so
/// a command recorded before such a copy ran with the bytes meant for the
/// commands after it (the title's TAA passes worked on a quarter of the
/// screen, `notes/uav-size.md`, "Copy order"). With the switch the title
/// list is cut at such a copy (`crate::list`) and a queue's piece is split
/// there into two host submissions (`crate::host::copy_order_parts`): the
/// first has run on the GPU before the copy is made. `0`, `keep` and
/// anything else leave it off (the diagnostics of `crate::host` read the
/// same variable).
///
/// This is side A of `WINMAC_AB` (`crate::ab`); what a list records reads
/// its title list's side ([`copy_order_split_at`]).
pub(crate) fn copy_order_split() -> Option<usize> {
    #[cfg(test)]
    if tests::FORCED_COPY_ORDER.load(std::sync::atomic::Ordering::Relaxed) > 0 {
        return Some(usize::MAX);
    }
    static RULE: OnceLock<Option<usize>> = OnceLock::new();
    *RULE.get_or_init(|| {
        let rule = copy_order(std::env::var("WINMAC_COPY_ORDER").ok().as_deref());
        match rule {
            Some(usize::MAX) => tracing::info!(
                "WINMAC_COPY_ORDER=split: a title copy that changes what earlier commands of its submission read starts a new host submission"
            ),
            Some(bytes) => tracing::info!(
                bytes,
                "WINMAC_COPY_ORDER=split:<bytes>: a title copy that changes a range of at most so many bytes that earlier commands of its submission read starts a new host submission"
            ),
            None => {}
        }
        rule
    })
}

/// mac: [`copy_order_split`] on `WINMAC_AB` side `b` (`crate::ab`): side
/// B is off where A splits, else every range, or `=<value>` by the rule.
pub(crate) fn copy_order_split_at(b: bool) -> Option<usize> {
    let a = copy_order_split();
    crate::ab::value_at(
        "WINMAC_COPY_ORDER",
        b,
        a,
        |a| if a.is_some() { None } else { Some(usize::MAX) },
        |v| copy_order(Some(v)),
    )
}

/// `WINMAC_COPY_ORDER`'s rule for the split: `split` is every read range,
/// `split:<bytes>` those of at most `bytes` (1 or more); anything else is
/// off.
fn copy_order(value: Option<&str>) -> Option<usize> {
    match value?.trim().strip_prefix("split")? {
        "" => Some(usize::MAX),
        bound => bound.strip_prefix(':')?.parse().ok().filter(|&bytes| bytes > 0),
    }
}

/// How the clamps of indirect draws are recorded (`crate::indirect`):
/// whether the clamps of a run of indirect draws go to the host list before
/// the one that draws, and whether a run's clamps are then one dispatch.
/// Both only with `WINMAC_BATCH_CLAMPS=1`; `hoist` moves the clamps and
/// leaves each a dispatch of its own (to tell the two steps apart in a
/// run). Off by default: each clamp is a dispatch of ours just before its
/// draw, about 4,200 a world frame, each between two draws.
///
/// This is side A of `WINMAC_AB` (`crate::ab`); lists read their title
/// list's side ([`batch_clamps_at`]).
pub(crate) fn batch_clamps() -> [bool; 2] {
    static ON: OnceLock<[bool; 2]> = OnceLock::new();
    *ON.get_or_init(|| {
        let [hoist, batch] = clamps(std::env::var("WINMAC_BATCH_CLAMPS").ok().as_deref());
        if hoist {
            tracing::info!(
                batch,
                "WINMAC_BATCH_CLAMPS: the clamps of a run of indirect draws go to the host list before it (batch: as one dispatch a run)"
            );
        }
        [hoist, batch]
    })
}

/// mac: [`batch_clamps`] on `WINMAC_AB` side `b` (`crate::ab`), a title
/// list's from its reset: side B is off where A hoists, else both, or
/// `=<value>` by the rule.
pub(crate) fn batch_clamps_at(b: bool) -> [bool; 2] {
    crate::ab::value_at(
        "WINMAC_BATCH_CLAMPS",
        b,
        batch_clamps(),
        |a| if a[0] { [false, false] } else { [true, true] },
        |v| clamps(Some(v)),
    )
}

/// `WINMAC_BATCH_CLAMPS`'s rule: hoisted, batched. `1` is both, `hoist`
/// the first alone; anything else is off.
fn clamps(value: Option<&str>) -> [bool; 2] {
    match value.map(str::trim) {
        Some("1") => [true, true],
        Some("hoist") => [true, false],
        _ => [false, false],
    }
}

/// Whether the clamps of indirect dispatches go to the host list before
/// too, as those of draws do with `WINMAC_BATCH_CLAMPS` (`crate::indirect`,
/// `crate::list`): `WINMAC_DISPATCH_CLAMPS=1`, and only where
/// `WINMAC_BATCH_CLAMPS` hoists (`1` batches them, `hoist` leaves each a
/// dispatch of its own). A run of them ends at the title's next barrier,
/// pipeline sync, copy, clear or immediate write, not at its dispatches.
/// Off by default: each indirect dispatch has a clamp of ours just before
/// it, about 960 a frame at the prison.
///
/// mac: on `WINMAC_AB` side `b` (`crate::ab`; false is the switch as set),
/// a title list's from its reset: asked for on that side (the opposite of
/// side A's asking, or `=<value>`), and only where that side hoists
/// ([`batch_clamps_at`]: a toggle of the draws' clamps takes these along).
pub(crate) fn dispatch_clamps_at(b: bool) -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        let asked = dispatch_rule(std::env::var("WINMAC_DISPATCH_CLAMPS").ok().as_deref());
        if asked && batch_clamps()[0] {
            tracing::info!(
                batch = batch_clamps()[1],
                "WINMAC_DISPATCH_CLAMPS: the clamps of a run of indirect dispatches go to the host list before it too (a run ends at the title's next barrier)"
            );
        } else if asked {
            tracing::warn!("WINMAC_DISPATCH_CLAMPS=1 does nothing without WINMAC_BATCH_CLAMPS=1 or hoist");
        }
        asked
    });
    crate::ab::flag_at("WINMAC_DISPATCH_CLAMPS", b, asked, |v| dispatch_rule(Some(v))) && batch_clamps_at(b)[0]
}

/// Whether the clamps of a run of indirect dispatches are one dispatch of
/// ours in the title's own host list (`crate::indirect::dispatch_batch`):
/// `WINMAC_DISPATCH_BATCH=1`, off by default. The run ends where `WINMAC_DISPATCH_CLAMPS`'s does, but
/// The title list is not cut: the first dispatch of a run records the
/// batch, the others add their entry to its table. Where
/// `WINMAC_DISPATCH_CLAMPS` hoists a dispatch's clamp, that comes first.
///
/// mac: on `WINMAC_AB` side `b` (`crate::ab`), a title list's from its
/// reset, as [`dispatch_clamps_at`].
pub(crate) fn dispatch_batch_at(b: bool) -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        let asked = dispatch_rule(std::env::var("WINMAC_DISPATCH_BATCH").ok().as_deref());
        if asked {
            tracing::info!(
                "WINMAC_DISPATCH_BATCH=1: the clamps of a run of indirect dispatches are one dispatch in the title's list (a run ends at the title's next barrier)"
            );
        }
        asked
    });
    crate::ab::flag_at("WINMAC_DISPATCH_BATCH", b, asked, |v| dispatch_rule(Some(v)))
}

/// Whether every BVH node test misses without reading the node
/// (`winmac_shader::emit::Options::bvh_miss`): `WINMAC_BVH_MISS=1`. Off by default. This line holds the structure
/// builder back, so the title's reflection rays walk memory that was never
/// built: at the boat, whole 8x8 tiles of the reflections came back dark
/// once the denoiser's history reached the lighting (`WINMAC_PLACED_TWIN`;
/// run 08-32-25 of 27 November without the ray binning pass had none).
pub(crate) fn bvh_miss() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("WINMAC_BVH_MISS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("WINMAC_BVH_MISS=1: every BVH node test misses without reading the node (the title's rays find nothing)");
        }
        on
    })
}

/// The BVH node test by node kind
/// (`winmac_shader::emit::Options::bvh_branch`): `WINMAC_BVH_BRANCH=1`,
/// each of the box and triangle tests in a branch on the node's kind
/// (measured elsewhere: ray-tracing shaders went from 1.41 to 1.23 ms a
/// frame); `=2`, that with a box node's bounds decoded on a branch per
/// layout. Mode 3 adds compact handling of parallel rays.
/// Mode 4 also branches before loading a box tail across a page.
/// Off (0) by default: both tests on every lane, as before.
/// Same results; it matters only where rays are traced
/// (`WINMAC_BVH_BUILDER=1`, the ray passes not skipped).
pub(crate) fn bvh_branch() -> u8 {
    static AT: OnceLock<u8> = OnceLock::new();
    *AT.get_or_init(|| {
        let at = match std::env::var("WINMAC_BVH_BRANCH").as_deref().map(str::trim) {
            Ok("1") => 1,
            Ok("2") => 2,
            Ok("3") => 3,
            Ok("4") => 4,
            _ => 0,
        };
        if at != 0 {
            tracing::info!("WINMAC_BVH_BRANCH={at}: BVH node tests branch on the node's kind");
        }
        at
    })
}

/// Whether a ray-tracing structure's shader view (dimension 11, no
/// resource) gives shaders its structure's address
/// (`descriptor::host::structure_location`): `WINMAC_STRUCTURE_VIEWS=1`,
/// Off by default: such a view's address
/// is 0, so a traversal that reads it as the structure's root walks memory
/// at 0 and every ray misses. On, the memory holding the structure is also
/// named in the page table, as a buffer view's is. Matters only with the
/// structures built (`WINMAC_BVH_BUILDER=1`) and the ray passes run.
pub(crate) fn structure_views() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("WINMAC_STRUCTURE_VIEWS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("WINMAC_STRUCTURE_VIEWS=1: a ray-tracing structure's view gives shaders its structure's address");
        }
        on
    })
}

/// mac, `WINMAC_METAL_RT=1` (off unless set; `docs/metal/ray-tracing-roadmap.md`, Stage 1):
/// Metal acceleration structures are built from the title's own builder calls, beside the
/// console's structures (`crate::bvh`, `crate::metal::rt`). It needs the builder running
/// (`WINMAC_BVH_BUILDER=1`): without it the switch is said to be ignored and stays off.
pub(crate) fn metal_rt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("WINMAC_METAL_RT").ok();
        let builder = std::env::var("WINMAC_BVH_BUILDER").ok();
        let on = metal_rt_setting(asked.as_deref(), builder.as_deref());
        if on && metal_rt_only() {
            tracing::info!("WINMAC_METAL_RT=only: Metal acceleration structures are built and the console's are not");
        } else if on {
            tracing::info!("WINMAC_METAL_RT=1: Metal acceleration structures are built beside the console's");
        } else if asked.as_deref().is_some_and(|v| v.trim() == "1") {
            tracing::warn!("WINMAC_METAL_RT=1 is ignored: it needs WINMAC_BVH_BUILDER=1");
        }
        on
    })
}

/// [`metal_rt`]'s rule: `WINMAC_METAL_RT` is `1` and `WINMAC_BVH_BUILDER` is `1` or `keep`.
/// Or it is `only`, whatever the builder's switch says.
fn metal_rt_setting(asked: Option<&str>, builder: Option<&str>) -> bool {
    asked.is_some_and(|v| v.trim() == "only") || (asked.is_some_and(|v| v.trim() == "1") && builder.is_some_and(|v| matches!(v.trim(), "1" | "keep")))
}

/// mac, `WINMAC_METAL_RT=only` (the roadmap's Stage 7): as `1`, and the console
/// builder's four functions are not called: the prebuild is answered with Metal's sizes, the
/// title's asks for a compacted size with the Metal structure's, the builder's programs never
/// run (nothing records them) and the title's structure memory is never written. A program
/// that still walks the console's structures (one with no replacement taken) has nothing to
/// walk: its dispatches are dropped and counted. `WINMAC_BVH_BUILDER` is not needed, and is
/// said to be ignored if set.
pub fn metal_rt_only() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("WINMAC_METAL_RT").is_ok_and(|v| v.trim() == "only");
        if on && std::env::var("WINMAC_BVH_BUILDER").is_ok_and(|v| matches!(v.trim(), "1" | "keep")) {
            tracing::warn!("WINMAC_METAL_RT=only: WINMAC_BVH_BUILDER is set and does nothing here: the builder's functions are not called");
        }
        on
    })
}

/// A switch on top of [`metal_rt`], `1` to be on: said once, with `what` it does.
fn metal_rt_and(on: &'static OnceLock<bool>, name: &str, what: &str) -> bool {
    *on.get_or_init(|| {
        let asked = std::env::var(name).is_ok_and(|v| v.trim() == "1");
        let on = asked && metal_rt();
        if on {
            tracing::info!("{name}=1: {what}");
        } else if asked {
            tracing::warn!("{name}=1 is ignored: it needs WINMAC_METAL_RT=1");
        }
        on
    })
}

/// mac, `WINMAC_METAL_RT_FREE=1` (off unless set; needs [`metal_rt`]; the roadmap's Stage 3): a
/// Metal structure, and its copy in the positions' pool, ends when the title frees the memory
/// its console structure is in (`xmem_free_bvh`, observed) and when streamed memory under it
/// is taken back (`crate::pager`). Unset, a structure ends only where its address is built at
/// again.
pub fn metal_rt_free() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    metal_rt_and(&ON, "WINMAC_METAL_RT_FREE", "a Metal structure ends when the title frees its structure memory or streamed memory under it is taken back")
}

/// mac, `WINMAC_METAL_RT_SIZES=1` (a diagnostic, off unless set; needs `WINMAC_METAL_RT=1`): at each
/// prebuild the console builder answers, Metal's sizes of the same inputs are asked too, and the
/// counters' lines have both sums: what `WINMAC_METAL_RT=only` would tell the title instead.
pub(crate) fn metal_rt_sizes() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    metal_rt_and(&ON, "WINMAC_METAL_RT_SIZES", "Metal's prebuild sizes are summed beside the console builder's")
}

/// mac, `WINMAC_METAL_RT_REFIT=1` (off unless set; needs [`metal_rt`]; the roadmap's Stage 3): a
/// build the title asks as an update of a bottom level where it stands, of a structure built
/// to allow updates and with the same triangles a geometry, is a Metal refit. Unset, and for
/// every other update, a full build.
pub(crate) fn metal_rt_refit() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    metal_rt_and(&ON, "WINMAC_METAL_RT_REFIT", "a bottom level's update where it stands is a Metal refit")
}

/// mac, `WINMAC_METAL_RT_COPY=1` (off unless set; needs [`metal_rt`]; Stage 3): the title's copy of
/// a bottom level makes a Metal structure of its own at the destination, copied on the title's
/// list. Unset, the destination names the source's structure.
pub(crate) fn metal_rt_copy() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    metal_rt_and(&ON, "WINMAC_METAL_RT_COPY", "The title's copy of a bottom level makes a Metal structure of its own")
}

/// mac, `WINMAC_METAL_RT_COMPACT=1` (off unless set; needs [`metal_rt_copy`]; Stage 3): a bottom
/// level built to allow compaction has its compacted size written into a buffer of the layer's
/// after its build, and the title's compacting copy of it, once that size is there, is a Metal
/// copy-and-compact into a structure of that size.
pub(crate) fn metal_rt_compact() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    metal_rt_and(&ON, "WINMAC_METAL_RT_COMPACT", "a compacting copy compacts the Metal structure") && metal_rt_copy()
}

/// mac, `WINMAC_METAL_RT_ORDERED=1` (off unless set; needs [`metal_rt`]): what a replacement reads
/// beside a top level (its instances' contributions, and their copies' places in the
/// positions' pool) is kept in one buffer per Metal structure and written by a copy on the
/// title's list beside the build, so it changes when the structure does, in the lists' order.
/// Unset, each build has a buffer of its own, and a dispatch bound to one build's buffer
/// reads it against whatever build of the same structure ran last before it.
pub(crate) fn metal_rt_ordered() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    metal_rt_and(&ON, "WINMAC_METAL_RT_ORDERED", "a top level's contributions and instance array are written on the list beside its build")
}

/// mac, `WINMAC_METAL_RT_VIEW=1` (off unless set; needs [`metal_rt`]): a map traced
/// straight down through the scene's Metal top level (the one with the most instances that
/// name a built bottom level) is drawn in a corner of the picture
/// (`crate::metal::rt`).
pub(crate) fn metal_rt_view() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("WINMAC_METAL_RT_VIEW").is_ok_and(|v| v.trim() == "1");
        let on = asked && metal_rt();
        if on {
            tracing::info!("WINMAC_METAL_RT_VIEW=1: a map traced through the scene's Metal top level is drawn in the top left corner");
        } else if asked {
            tracing::warn!("WINMAC_METAL_RT_VIEW=1 is ignored: it needs WINMAC_METAL_RT=1");
        }
        on
    })
}

/// mac, `WINMAC_METAL_RT_DECODE` (on unless `0`; under [`metal_rt`]): a geometry with the
/// console's packed indices (index format 53) or quantised positions (vertex format 16) is
/// decoded by a compute pass of the layer's ahead of its Metal build (`crate::metal::rt`,
/// `DECODE` and `POSITIONS`). `0`: such a geometry refuses its bottom level and is
/// counted by format, as before the passes were there, so the two can be compared.
pub(crate) fn metal_rt_decode() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = metal_rt_decode_setting(std::env::var("WINMAC_METAL_RT_DECODE").ok().as_deref());
        if !on && metal_rt() {
            tracing::info!("WINMAC_METAL_RT_DECODE=0: bottom levels with packed indices or quantised positions get no Metal structure");
        }
        on
    })
}

/// mac, `WINMAC_METAL_RT_CHECK=1` (a diagnostic, off unless set; under [`metal_rt`]): each
/// geometry a Metal build is recorded for has its inputs read on the CPU at the call, and
/// what a build or a decode pass would read out of bounds is counted and said
/// (`crate::metal::rt`, `check`).
pub(crate) fn metal_rt_check() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("WINMAC_METAL_RT_CHECK").is_ok_and(|v| v.trim() == "1"))
}

/// [`metal_rt_decode`]'s rule: on unless the variable is `0`.
fn metal_rt_decode_setting(asked: Option<&str>) -> bool {
    asked.is_none_or(|v| v.trim() != "0")
}

/// Whether a vector buffer load through a descriptor a program builds
/// around its own constant table reads the table
/// (`winmac_shader::emit::Options::code_table_loads`):
/// `WINMAC_CODE_TABLE_LOADS=1`. Off by default: such a load is a missing
/// value, as before, which has left the display LUT one value and the world
/// flat grey.
pub(crate) fn code_table_loads() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("WINMAC_CODE_TABLE_LOADS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("WINMAC_CODE_TABLE_LOADS=1: buffer loads through a descriptor around the code's constant table read the table");
        }
        on
    })
}

/// Whether a read of title memory that crosses onto the next 64 KiB page
/// reads that page's copy (`winmac_shader::emit::Options::cross_page_reads`):
/// `WINMAC_CROSS_PAGE_READS=1`. Off by default: the dwords past the first page then read
/// through its copy, 0 where another copy follows, as before.
pub(crate) fn cross_page_reads() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("WINMAC_CROSS_PAGE_READS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("WINMAC_CROSS_PAGE_READS=1: a title-memory read that crosses onto the next page reads that page's copy");
        }
        on
    })
}

/// Whether the dwords of one console load are read four a call
/// (`winmac_shader::emit::Options::wide_loads`): bit 64 of
/// `WINMAC_SHADER_OPT` (a number, decimal or `0x` hex; its other bits are
/// not read here). Off by default. Measured: 19
/// to 29 ms less GPU time of about 150 in a recorded frame on the same Wine
/// and D3DMetal route.
pub(crate) fn wide_loads() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let env = std::env::var("WINMAC_SHADER_OPT").ok();
        let on = match env.as_deref() {
            Some(v) => shader_opt_wide(Some(v)),
            None => {
                #[cfg(windows)]
                {
                    crate::metal::on()
                }
                #[cfg(not(windows))]
                {
                    false
                }
            }
        };
        if on {
            tracing::info!("wide_loads on: the dwords of one console load are read four a call where that is exact");
        }
        on
    })
}

/// `WINMAC_SHADER_OPT`'s bit 64; off when unset or unreadable.
fn shader_opt_wide(value: Option<&str>) -> bool {
    let bits = value.map(str::trim).and_then(|v| match v.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => v.parse().ok(),
    });
    bits.is_some_and(|b: u32| b & 64 != 0)
}

/// The clean-up passes over each translated module
/// (`winmac_shader::emit::Options::shader_clean`): `WINMAC_SHADER_CLEAN=1` turns them on, every
/// pass unless `WINMAC_SHADER_CLEAN_PASSES` names some (a mask of
/// `winmac_shader::emit::clean`'s bits, decimal or `0x` hex: 1 dead code,
/// 2 constants and identities, 4 one instruction for one value, 8 what a
/// branch taken says, 16 one read for one place within a block). Off by
/// default. Exact: fewer instructions, the same results. It changes every
/// translation, so the first run with it translates every program again.
pub(crate) fn shader_clean() -> u32 {
    static PASSES: OnceLock<u32> = OnceLock::new();
    *PASSES.get_or_init(|| {
        let on = std::env::var("WINMAC_SHADER_CLEAN").ok();
        let passes = std::env::var("WINMAC_SHADER_CLEAN_PASSES").ok();
        let passes = shader_clean_passes(on.as_deref(), passes.as_deref());
        if passes != 0 {
            tracing::info!(passes, "WINMAC_SHADER_CLEAN=1: translated modules get the clean-up passes");
        }
        passes
    })
}

/// [`shader_clean`]'s passes from the two variables; 0 (off) unless the
/// first is `1`, every pass unless the second is a number.
fn shader_clean_passes(on: Option<&str>, passes: Option<&str>) -> u32 {
    if on.map(str::trim) != Some("1") {
        return 0;
    }
    let all = winmac_shader::emit::clean::ALL;
    let mask = passes.map(str::trim).and_then(|v| match v.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => v.parse().ok(),
    });
    mask.map_or(all, |m: u32| m & all)
}

#[cfg(test)]
mod shader_clean_tests {
    use super::shader_clean_passes;

    #[test]
    fn the_clean_up_switch_is_off_or_names_its_passes() {
        let all = winmac_shader::emit::clean::ALL;
        assert_eq!(shader_clean_passes(None, None), 0);
        assert_eq!(shader_clean_passes(Some("0"), Some("31")), 0);
        assert_eq!(shader_clean_passes(Some("on"), None), 0);
        assert_eq!(shader_clean_passes(Some(" 1 "), None), all);
        assert_eq!(shader_clean_passes(Some("1"), Some("lots")), all);
        assert_eq!(shader_clean_passes(Some("1"), Some("6")), 6);
        assert_eq!(shader_clean_passes(Some("1"), Some("0x1")), 1);
        assert_eq!(shader_clean_passes(Some("1"), Some("0xffff")), all);
        assert_eq!(shader_clean_passes(Some("1"), Some("0")), 0);
    }
}

#[cfg(test)]
mod wide_load_tests {
    use super::shader_opt_wide;

    #[test]
    fn the_shader_opt_bit_is_read_or_off() {
        assert!(!shader_opt_wide(None));
        assert!(!shader_opt_wide(Some("0")));
        assert!(shader_opt_wide(Some(" 64 ")));
        assert!(shader_opt_wide(Some("0x40")));
        assert!(shader_opt_wide(Some("127")));
        assert!(!shader_opt_wide(Some("31")), "the other bits are not this one");
        assert!(!shader_opt_wide(Some("on")));
    }
}

/// Whether 16-bit float results are the
/// host's conversion and the fused `v_fma_f16` an f32 multiply-add before it
/// (`winmac_shader::emit::Options::f16_host`, `lower::host16` there): only
/// with `WINMAC_F16_HOST=1`. The results are the exact forms' where the
/// host's conversion rounds to nearest even and keeps f16 denormals, apart
/// from a fused multiply-add whose f32 sum lands on an f16 midpoint (one
/// f16 ulp). D3DMetal's conversion is measured by
/// `tools/macos/f16-host-probe.sh`. Measured 30 Nov on the M4 Pro: D3DMetal's
/// f32-to-f16 conversion truncates (217,095 of about 508,000 probed inputs
/// one f16 step toward zero), so the switch is not exact here and must stay
/// off (`notes/shader-compare.md`, last section).
pub(crate) fn f16_host() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_F16_HOST").ok().as_deref(), false);
        if on {
            tracing::info!("WINMAC_F16_HOST=1: 16-bit float results go through the host's conversion, fused f16 multiply-adds through an f32 multiply-add");
        }
        on
    })
}

/// M5-specific exact arithmetic and lane demand. The stages are
/// selected independently. A user-specified conversion policy wins.
pub(crate) fn m5_stage(stage: &str) -> bool {
    static COMPUTE: OnceLock<bool> = OnceLock::new();
    static PIXEL: OnceLock<bool> = OnceLock::new();
    static MESH: OnceLock<bool> = OnceLock::new();
    static VERTEX: OnceLock<bool> = OnceLock::new();
    let (slot, name) = match stage {
        "compute" => (&COMPUTE, "WINMAC_M5_COMPUTE"),
        "pixel" => (&PIXEL, "WINMAC_M5_PIXEL"),
        "mesh" => (&MESH, "WINMAC_M5_MESH"),
        "vertex" => (&VERTEX, "WINMAC_M5_VERTEX"),
        _ => return false,
    };
    *slot.get_or_init(|| {
        let on = !f16_host() && setting(std::env::var(name).ok().as_deref(), false);
        if on {
            tracing::info!("{name}=1: using M5 {stage} shader optimizations");
        }
        on
    })
}

/// Opt-in (`WINMAC_M5_LINKED=1`, off by default): apply per-stage M5 shader
/// optimizations inside `pipeline::translate_linked` so linked `MS+PS` pairs
/// (241 heavy G-buffer pairs in a dense place) do not
/// silently fall back to plain `runtime_options()` with `shader_clean = 0`.
pub(crate) fn m5_linked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !f16_host() && setting(std::env::var("WINMAC_M5_LINKED").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_LINKED=1: applying per-stage M5 compiler stack to linked mesh/pixel pairs"
            );
        }
        on
    })
}

/// Whether rectangle-list geometry emulation emits a 4-vertex triangle strip
/// (`winmac_shader::emit::rectangle_gs_strip`, `maxvertexcount(4)`, exact
/// provoking vertices for integer and `PSV0` `nointerpolation` float outputs)
/// instead of two separate 3-vertex triangles (`maxvertexcount(6)`).
/// Only with `WINMAC_RECT_STRIP=1`. Off by default.
pub(crate) fn rect_strip() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_RECT_STRIP").ok().as_deref(), false);
        if on {
            tracing::info!("WINMAC_RECT_STRIP=1: rectangle-list geometry emulation emits 4-vertex triangle strips");
        }
        on
    })
}

/// Whether no-VB `RECTANGLE_LIST` pipelines (tiled lighting and weathering,
/// `R14`) rewrite eligible pure `SV_VertexID` vertex shaders into direct 6-vertex-per-rect
/// `MTLPrimitiveTypeTriangle` vertex shaders (`WINMAC_RECT_DIRECT_VS=1`), bypassing
/// 2-stage MSC `Object+Mesh` geometry-shader emulation. Off by default.
pub(crate) fn rect_direct_vs() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_RECT_DIRECT_VS").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_RECT_DIRECT_VS=1: direct 1-stage VS+PS RECTANGLE_LIST bypass enabled (R14)"
            );
        }
        on
    })
}

fn early_compute_opt_from(value: Option<&str>) -> u8 {
    match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true") => 1,
        Some("2" | "sort") => 2,
        _ => 0,
    }
}

/// Opt-in Metal 4 early-compute barrier-drain optimization (`WINMAC_M4_EARLY_COMPUTE_OPT`,
/// off by default):
/// `0`: off (byte-identical command stream);
/// `1` (`1`/`on`/`true`): tag whitelisted independent early-compute `K_DISPATCH` commands
///   (HSS / Skinning / Blendshape / Hair-Strand / Imposter / RotationFixup) with
///   `DISPATCH_NO_AUTO_BARRIER` (bit 32 of operand 10, `tz`) so the Metal 4 bridge
///   suppresses synthetic `cur_cpipe != o[0]` `bar_auto` drains between consecutive
///   whitelisted dispatches while preserving every real D3D12/D3D12X barrier;
/// `2` (`2`/`sort`): also stably bucket-sort consecutive whitelisted dispatches within
///   each barrier-free epoch by pipeline handle (preserving first-seen pipeline order
///   and exact intra-pipeline dispatch order).
pub(crate) fn early_compute_opt() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = early_compute_opt_from(std::env::var("WINMAC_M4_EARLY_COMPUTE_OPT").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M4_EARLY_COMPUTE_OPT: early-compute no-auto-barrier optimization enabled"
            );
        }
        mode
    })
}

fn mid_compute_opt_from(value: Option<&str>) -> u8 {
    match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "t1") => 1,
        Some("2" | "all" | "t2") => 2,
        _ => 0,
    }
}

/// Opt-in Metal 4 mid/late-frame compute barrier-drain optimization (`WINMAC_M4_MID_COMPUTE_OPT`,
/// off by default; requires `WINMAC_M4_EARLY_COMPUTE_OPT >= 1` for the bridge to decode bit 32):
/// `0`: off (byte-identical command stream);
/// `1` (`1`/`on`/`true`/`t1`): tag Tier-1 provably disjoint D3D12-barrier-clean `D -> D` epochs
///   (BatchCull, Atmosphere/Clouds/Sky/Fog, Hair Constraints, Sun Shadow MinMax/Dilate cascades,
///   and disjoint bin/volume clears & readbacks) with `DISPATCH_NO_AUTO_BARRIER` (strictly in
///   submission order, no epoch reordering);
/// `2` (`2`/`all`/`t2`): Tier 1 plus Tier-2 independent `D -> D` pairs (shadow masks with and
///   without hair, sky tables and light maps, etc.).
/// Strictly excludes the clear and the sum of the exposure histogram
/// (the `serial_compute=0` white-screen hazard) and all unverified/potential-RAW transitions.
pub(crate) fn mid_compute_opt() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = mid_compute_opt_from(std::env::var("WINMAC_M4_MID_COMPUTE_OPT").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M4_MID_COMPUTE_OPT: mid/late-frame compute no-auto-barrier optimization enabled"
            );
        }
        mode
    })
}

fn ind_compute_opt_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in Metal 4 indirect-compute-to-direct-compute (`I -> D`) no-auto-barrier optimization
/// (`WINMAC_M4_IND_COMPUTE_OPT`, off by default; requires `WINMAC_M4_EARLY_COMPUTE_OPT >= 1`
/// for the bridge to decode bit 32 on `K_INDIRECT(2)` `o[15]` and `K_DISPATCH` `o[10]`, and
/// pairs with `WINMAC_M4_MID_COMPUTE_OPT >= 1` for Tier-1 `D` receivers such as
/// a sky light gather and a density gather that is read back):
/// `0` (default): off (byte-identical command stream);
/// `1` (`1`/`on`/`true`): tag the 8 audited D3D12-clean indirect compute producers (Tier 3)
///   and 5 new direct compute receivers (Tier 4) in `ENC #118/#125/#126/#152` so Metal 4
///   preserves `m4_c_last_no_auto` across `K_INDIRECT(2)` and elides the synthetic `I -> D`
///   `bar_auto` drain while keeping cull arguments -> depth copy,
///   screen space resolve -> deferred light, and
///   raymarch reconstruction -> scattering volume guarded.
pub(crate) fn ind_compute_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = ind_compute_opt_from(std::env::var("WINMAC_M4_IND_COMPUTE_OPT").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_M4_IND_COMPUTE_OPT=1: audited I->D indirect-to-direct compute no-auto-barrier optimization enabled"
            );
        }
        on
    })
}

fn m4_defer_clears_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in D3D12 Enhanced-Barrier-aware pending-clear deferral (`WINMAC_M4_DEFER_CLEARS`,
/// off by default): keeps deferred full-target RTV/DSV clears parked across intervening
/// compute dispatches (culling, a depth pyramid, hair) and
/// unrelated render passes (`start_pass`) so their target render pass (`2048x8192` D16
/// Sun Shadow Atlas, `6-MRT` G-Buffer, etc.) opens with TBDR
/// `MTLLoadActionClear` (`[CS]`) instead of standalone clear-store + `[LS]` DRAM reload.
///
/// Soundness relies on D3D12's rules for compressed targets: any compute or
/// graphics shader reading a cleared RTV/DSV as SRV/UAV must be preceded by a
/// `D3D12_TEXTURE_BARRIER` transitioning that resource out of `RENDER_TARGET` /
/// `DEPTH_STENCIL_WRITE`, which `barrier_groups()` flushes ahead of the barrier (together
/// with placement-heap alias, same-handle subresource, depth-twin, copy/UAV, discard, and
/// `close_with` guards).
pub(crate) fn m4_defer_clears() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m4_defer_clears_from(std::env::var("WINMAC_M4_DEFER_CLEARS").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_M4_DEFER_CLEARS=1: D3D12 barrier-aware pending-clear deferral across compute & unrelated passes enabled"
            );
        }
        on
    })
}

fn m4_tex_blit_ov_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in Metal 4 subresource-granularity texture-blit overlap (`WINMAC_M4_TEX_BLIT_OV`,
/// off by default): tracks `(slice << 8) | level` ranges in `submit_metal4_impl` for
/// `K_UPLOAD`, `K_COPY_TEXTURE`, and `K_DOWNLOAD` (overlapping multi-mip/multi-slice
/// streaming uploads up to `876`/fr) and omits redundant Metal 4 bookend `s.barrier()`
/// calls around `CopyTextureRegion(X)` / `CopyResource(X)` in `list/metal.rs`.
pub(crate) fn m4_tex_blit_ov() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m4_tex_blit_ov_from(std::env::var("WINMAC_M4_TEX_BLIT_OV").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_M4_TEX_BLIT_OV=1: Metal 4 subresource texture-blit overlap & bookend barrier elision enabled"
            );
        }
        on
    })
}

/// Independently selectable, only considered after the M5 compute opt-in.
pub(crate) fn m5_unsigned() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| setting(std::env::var("WINMAC_M5_UINT").ok().as_deref(), false))
}

/// Bit-exact M5 float-lowering simplifications (`emit::Options::m5_float_opt`):
/// `0` (default): off, byte-identical baseline;
/// `1` (`1`/`all`): nonzero-const `legacy_mul`, `FMin(|a|,|b|)` `legacy_mul`,
///   2-op `max(x,+0)` / `min(x,-0)`, redundant `max_min` `ftz` skip + denormal-free
///   producers, and 4-op `write_f` `omod`;
/// `2` (`no-fmin`/`safe`, recommended): all rules except dynamic `FMin(|a|,|b|)`;
/// `3` (`fmin`): dynamic `FMin(|a|,|b|)` in `legacy_mul` only (for non-constant pairs).
pub(crate) fn m5_float_opt() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = match std::env::var("WINMAC_M5_FLOAT_OPT").ok().as_deref().map(str::trim) {
            Some("1" | "all") => 1,
            Some("2" | "no-fmin" | "safe") => 2,
            Some("3" | "fmin") => 3,
            Some("4" | "coil" | "tree") => 4,
            _ => 0,
        };
        if mode != 0 {
            tracing::info!(mode, "WINMAC_M5_FLOAT_OPT: enabling M5 bit-exact float-lowering rules");
        }
        mode
    })
}

/// Parses a C `strtoull(..., NULL, 0)` unsigned integer (decimal, `0x`/`0X` hex,
/// or leading-`0` octal). Returns `None` on empty or malformed input.
fn parse_c_u64(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else if s.len() > 1 && s.starts_with('0') {
        u64::from_str_radix(&s[1..], 8).ok()
    } else {
        s.parse::<u64>().ok()
    }
}

/// Mirrors `tools/macos/metal-bridge.sh::ir_compat_flags()` with GPU-family awareness:
/// `WINMAC_METAL_IR_FLAGS` overrides `WINMAC_METAL_BOUNDS` (bit 0 = bounds ON);
/// otherwise `WINMAC_METAL_BOUNDS` uses exact string compare (`!= "0"`), with
/// Apple 10 (M5, `gpu_family >= 1010`) defaulting to bounds OFF when unset and
/// Apple 7–9 (M1–M4, `gpu_family < 1010`) defaulting to bounds ON.
fn metal_bounds_off_for_family(ir_flags: Option<&str>, metal_bounds: Option<&str>, gpu_family: Option<u32>) -> bool {
    if let Some(forced) = ir_flags.filter(|s| !s.is_empty()) {
        return parse_c_u64(forced).is_some_and(|bits| bits & 1 == 0);
    }
    match metal_bounds {
        Some(v) => v == "0",
        None => match gpu_family {
            Some(f) => f >= 1010,
            None => !crate::rc_family(),
        },
    }
}

#[cfg(test)]
fn metal_bounds_off_apple10_from(ir_flags: Option<&str>, metal_bounds: Option<&str>) -> bool {
    metal_bounds_off_for_family(ir_flags, metal_bounds, Some(1010))
}

pub(crate) fn metal_bounds_off_apple10() -> bool {
    let ir_flags = std::env::var("WINMAC_METAL_IR_FLAGS").ok();
    let metal_bounds = std::env::var("WINMAC_METAL_BOUNDS").ok();
    let gpu_family = std::env::var("WINMAC_METAL_GPU_FAMILY")
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());
    metal_bounds_off_for_family(ir_flags.as_deref(), metal_bounds.as_deref(), gpu_family)
}

fn m5_wide_window_from(value: Option<&str>, bounds_off: bool) -> u8 {
    let requested = match value.map(str::trim) {
        Some("1" | "on") => 8,
        Some(v) => match v.parse::<u8>() {
            Ok(n @ 2..=32) => n,
            _ => 0,
        },
        None => 0,
    };
    if requested != 0 && !bounds_off {
        return 0;
    }
    requested
}

/// Opt-in M5 wide raw-buffer load coalescing (`WINMAC_M5_WIDE_WINDOW`,
/// `emit::Options::m5_wide_window`):
/// `0` (default): off, byte-identical baseline;
/// `1` (`1`/`on`): coalesce same-handle RO `rawBufferLoad`s with gap `<= 8` dwords;
/// `2..=32`: custom max dword gap.
/// Automatically gated OFF if Metal bounds checks are enabled on Apple 10
/// (`WINMAC_METAL_BOUNDS=1` or `WINMAC_METAL_IR_FLAGS` bit 0 set).
pub(crate) fn m5_wide_window() -> u8 {
    static GAP: OnceLock<u8> = OnceLock::new();
    *GAP.get_or_init(|| {
        let raw = std::env::var("WINMAC_M5_WIDE_WINDOW").ok();
        let bounds_off = metal_bounds_off_apple10();
        let gap = m5_wide_window_from(raw.as_deref(), bounds_off);
        if gap != 0 {
            tracing::info!(
                gap,
                "WINMAC_M5_WIDE_WINDOW: coalescing same-handle RO rawBufferLoad ops into load4"
            );
        } else if m5_wide_window_from(raw.as_deref(), true) != 0 && !bounds_off {
            tracing::warn!(
                "WINMAC_M5_WIDE_WINDOW suppressed because Metal bounds checks are ON"
            );
        }
        gap
    })
}

fn m5_remat_ro_from(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1" | "on" | "auto") => 1,
        Some("2" | "all") => 2,
        Some("3" | "loopfree" | "rt") => 3,
        Some("4" | "ps" | "cbv") => 4,
        _ => 0,
    }
}

/// Opt-in M5 read-only raw-buffer load rematerialisation (`WINMAC_M5_REMAT_RO`,
/// `emit::Options::m5_remat_ro`):
/// `0` (default): off, byte-identical baseline;
/// `1` (`1`/`on`/`auto`): rematerialise RO raw-buffer loads into loops when
///   `handle_count < 120 && has_loops` (with backward-BFS buffer-write alias guard);
/// `2` (`2`/`all`): force rematerialisation regardless of handle count.
pub(crate) fn m5_remat_ro() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = m5_remat_ro_from(std::env::var("WINMAC_M5_REMAT_RO").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_REMAT_RO: rematerialising read-only rawBufferLoad ops near loop uses"
            );
        }
        mode
    })
}

fn m5_narrow16_from(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1" | "nonan" | "strict") => 1,
        Some("2" | "safe" | "auto") => 2,
        Some("3" | "all" | "force") => 3,
        Some("4" | "stage" | "ps-uncapped") => 4,
        Some("5" | "dense" | "v5") => 5,
        _ => 0,
    }
}

/// Opt-in M5 `narrow16` native FP16 / non-NaN cleanup (`WINMAC_M5_NARROW16`,
/// `emit::Options::m5_narrow16`):
/// `0` (default): off, byte-identical baseline;
/// `1` (`1`/`nonan`/`strict`): strictly bit-exact non-NaN proven sites only
///   (e.g. `v_med3_f32`-clamped SH packs) + exact `legacyF16ToF32(CONST)` folding;
/// `2` (`2`/`safe`/`auto`, recommended): all safe `narrow16` sites excluding
///   spill-sensitive giant low-site shaders (unlocks native M5 AGX FP16 ALU);
/// `3` (`3`/`all`/`force`): unguarded mode `2` for A/B testing.
pub(crate) fn m5_narrow16() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = m5_narrow16_from(std::env::var("WINMAC_M5_NARROW16").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_NARROW16: optimising narrow16 NaN-payload fixups for native M5 AGX FP16"
            );
        }
        mode
    })
}

/// Bit-exact M5 `v_med3_f32` lowering (`WINMAC_M5_MED3`, `emit::Options::m5_med3`):
/// replaces 5x `max_min_flushed` (~74 IR ops) with 2-3 op constant clamps and a
/// single-fixup M5 median. Default off (byte-identical baseline).
pub(crate) fn m5_med3() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_MED3").ok().as_deref(), false);
        if on {
            tracing::info!("WINMAC_M5_MED3=1: enabling bit-exact M5 v_med3_f32 lowering");
        }
        on
    })
}

fn m5_float_clean_from(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1" | "on" | "true" | "v1") => 1,
        Some("2" | "lmul" | "v2") => 2,
        Some("3" | "skin" | "v3" | "all") => 3,
        Some("4" | "rsqrt" | "soz" | "v4") => 4,
        Some("5" | "skin2" | "unorm8" | "grid" | "v5") => 5,
        Some("6" | "shield" | "v6") => 6,
        Some("7" | "dom" | "v7") => 7,
        Some("8" | "fma" | "v8") => 8,
        Some("9" | "round" | "v9") => 9,
        _ => 0,
    }
}

/// Bit-exact global `ftz`, `max_min_sz` (`1`), `legacy_mul` (`2`, `P8-3`), sign-bit/skin/wave
/// (`3`), `rsqrt`/SOZ (`4`), and bounded-int dyadic-grid + FMA SOZ (`5`, `W3-3B`)
/// redundancy elimination (`WINMAC_M5_FLOAT_CLEAN`, `emit::Options::m5_float_clean`).
/// Default off (byte-identical baseline).
pub(crate) fn m5_float_clean() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = m5_float_clean_from(std::env::var("WINMAC_M5_FLOAT_CLEAN").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_FLOAT_CLEAN: enabling bit-exact global float cleanup"
            );
        }
        mode
    })
}

/// Strictly 0-ULP bit-exact structural `u8`/`u16` normalized skinning-weight reciprocal and
/// weight-flag simplification (`WINMAC_M5_SKIN_UNORM8=1`, `emit::Options::m5_skin_unorm8`,
/// `W3-3A`). Default off (byte-identical baseline).
pub(crate) fn m5_skin_unorm8() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_SKIN_UNORM8").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_SKIN_UNORM8=1: enabling 0-ULP structural u8/u16 skinning-weight reciprocal + flag opt"
            );
        }
        on
    })
}

fn m5_light_descalar_from(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1" | "on" | "true" | "pure") => 1,
        Some("2" | "textured" | "all") => 2,
        Some("3" | "pixel" | "ps") => 3,
        _ => 0,
    }
}

/// Bit-exact de-scalarisation of wave-scalarized bitmask light loops
/// (`WINMAC_M5_LIGHT_DESCALAR`, `emit::Options::m5_light_descalar`):
/// `1` (`1`/`pure`): pure-math compute light loops only;
/// `2` (`2`/`textured`/`all`, `P8-1`): also unlocks textured-light compute loops by upgrading
///   dynamic `createHandleFromHeap` handles inside `body_bbs` to `nonUniform=true`;
/// `3` (`3`/`pixel`/`ps`, `P10`): also unlocks Pixel Shader `unionScan` light loops
///   (`select(isHelperLane(), rem, waveReadLaneFirst(rem))` + `pick`-uniform body `waveReadLaneFirst` elision).
/// Default off (byte-identical baseline).
pub(crate) fn m5_light_descalar() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode =
            m5_light_descalar_from(std::env::var("WINMAC_M5_LIGHT_DESCALAR").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_LIGHT_DESCALAR: enabling bit-exact light-loop de-scalarisation"
            );
        }
        mode
    })
}

fn m5_tgsm_spill_from(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1" | "on" | "true" | "auto") => 48,
        Some(s) => s.parse::<u8>().ok().filter(|&n| (4..=96).contains(&n)).unwrap_or(0),
        None => 0,
    }
}

/// Opt-in zero-barrier per-lane `addrspace(3)` TGSM spill staging (`WINMAC_M5_TGSM_SPILL`,
/// `emit::Options::m5_tgsm_spill`, `P8-4`/`P9-V5.3`, single-SIMDgroup 32-thread compute only):
/// `0` off (default), `1`/`on` = `48` slots (`6,144 B` TGSM), or `4..=96` explicit cap.
pub(crate) fn m5_tgsm_spill() -> u8 {
    static SLOTS: OnceLock<u8> = OnceLock::new();
    *SLOTS.get_or_init(|| {
        let slots = m5_tgsm_spill_from(std::env::var("WINMAC_M5_TGSM_SPILL").ok().as_deref());
        if slots != 0 {
            tracing::info!(
                slots,
                "WINMAC_M5_TGSM_SPILL: staging long-lived 32-thread compute spills in zero-barrier TGSM"
            );
        }
        slots
    })
}

/// Opt-in extension of `clean::M5_UINT` direct unsigned `v_cvt_u32_f32` conversion to
/// Pixel, Mesh, and Vertex stages (`WINMAC_M5_UINT_ALL=1`, `P9-V5.2`). Default off.
pub(crate) fn m5_uint_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_UINT_ALL").ok().as_deref(), false);
        if on {
            tracing::info!("WINMAC_M5_UINT_ALL=1: extending M5_UINT unsigned float conversion to Pixel/Mesh/Vertex");
        }
        on
    })
}

fn m5_tgsm_color_from(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1" | "on" | "true" | "color") => 1,
        Some("2" | "loop" | "preheader" | "all") => 2,
        Some("3" | "w64" | "compact") => 3,
        Some("4" | "snap" | "g47") => 4,
        Some("5" | "inloop" | "v5") => 5,
        Some("6" | "coexist" | "v6") => 6,
        Some("7" | "coexist32" | "v7") => 7,
        _ => 0,
    }
}

/// Opt-in CFG-interference TGSM slot coloring (`WINMAC_M5_TGSM_COLOR=1|2|3`, `P10-V6.1` / Wave 2,
/// compute only): `0` off (default), `1` CFG-colored slot reuse + 6k live-inst gate
/// (unlocks the large gathers), `2` mode 1 + pre-loop RO TGSM reload inside loops,
/// `3` mode 2 + 64-thread (`<= 8 KiB`) & compact (`>= 2.5k` insts) severe-spill unlock.
pub(crate) fn m5_tgsm_color() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = m5_tgsm_color_from(std::env::var("WINMAC_M5_TGSM_COLOR").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_TGSM_COLOR: enabling CFG-interference TGSM spill slot coloring"
            );
        }
        mode
    })
}

fn m5_addr_wide_v2_from(value: Option<&str>, bounds_off: bool) -> bool {
    bounds_off && setting(value.map(str::trim), false)
}

/// Opt-in M5 wide raw-buffer load coalescing v2 (`WINMAC_M5_ADDR_WIDE_V2=1`, `P10-V6.2`):
/// thread-aware/u24 bounds, affine + recursive address splitting, mixed-mask merging, and
/// dominator-safe reverse-order hoisting. Suppressed whenever Metal bounds checks are ON.
pub(crate) fn m5_addr_wide_v2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let raw = std::env::var("WINMAC_M5_ADDR_WIDE_V2").ok();
        let bounds_off = metal_bounds_off_apple10();
        let on = m5_addr_wide_v2_from(raw.as_deref(), bounds_off);
        if on {
            tracing::info!(
                "WINMAC_M5_ADDR_WIDE_V2=1: enabling wide_window_v2 address/u24/mixed-mask load coalescing"
            );
        } else if m5_addr_wide_v2_from(raw.as_deref(), true) && !bounds_off {
            tracing::warn!(
                "WINMAC_M5_ADDR_WIDE_V2 suppressed because Metal bounds checks are ON"
            );
        }
        on
    })
}

/// Opt-in provable LDS bounds-check elision + straight-line `ds_write` CFG-diamond
/// unshattering (`WINMAC_M5_LDS_OPT=1`, `P10-V6.3`). Default off.
pub(crate) fn m5_lds_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_LDS_OPT").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_LDS_OPT=1: eliding provable LDS bounds checks and unshattering ds_write diamonds"
            );
        }
        on
    })
}

/// Opt-in Wave64 `@lockstep` / `@exchange0` static per-site ping-pong double-buffering +
/// threadgroup-uniform ballot elision (`WINMAC_M5_LOCKSTEP_PP=1`, `P10-V6.4`, compute only).
pub(crate) fn m5_lockstep_pp() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_LOCKSTEP_PP").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_LOCKSTEP_PP=1: enabling static per-site @lockstep/@exchange0 ping-pong and uniform ballot elision"
            );
        }
        on
    })
}

fn m5_lockstep_bar_fuse_mode_from(value: Option<&str>) -> u8 {
    match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true") => 1,
        Some("2" | "selective" | "noncull" | "v2") => 2,
        Some("3" | "selective_hair" | "v3") => 3,
        _ => 0,
    }
}

fn m5_lockstep_bar_fuse_from(value: Option<&str>) -> bool {
    m5_lockstep_bar_fuse_mode_from(value) == 1
}

/// Opt-in Wave 7 `W7-1` (`1`) + Wave 8 selective non-cull `W7-1 v2` (`2` / `3`)
/// (`WINMAC_M5_LOCKSTEP_BAR_FUSE=0|1|2|3`):
/// - `0`: off (default, byte-identical baseline).
/// - `1`: all compute `v1` (byte-identical to B12.0/B12.1).
/// - `2`: the programs the title profile lists (`[compute] bar_fuse`), with `v2` RO-read batching.
/// - `3`: mode `2` and those of `bar_fuse_more`.
pub(crate) fn m5_lockstep_bar_fuse_mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = m5_lockstep_bar_fuse_mode_from(
            std::env::var("WINMAC_M5_LOCKSTEP_BAR_FUSE").ok().as_deref(),
        );
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_LOCKSTEP_BAR_FUSE: enabling Wave64 @exchange/@lockstep barrier fusion"
            );
        }
        mode
    })
}

/// Legacy `bool` accessor (true iff `WINMAC_M5_LOCKSTEP_BAR_FUSE=1`) preserving `shader_replace.rs`.
pub(crate) fn m5_lockstep_bar_fuse() -> bool {
    m5_lockstep_bar_fuse_mode() == 1
}

#[cfg(test)]
mod m5_lockstep_bar_fuse_switch_tests {
    use super::{m5_lockstep_bar_fuse_from, m5_lockstep_bar_fuse_mode_from};

    #[test]
    fn parses_m5_lockstep_bar_fuse_with_safe_off_default() {
        assert!(!m5_lockstep_bar_fuse_from(None));
        assert!(!m5_lockstep_bar_fuse_from(Some("")));
        assert!(!m5_lockstep_bar_fuse_from(Some("0")));
        assert!(!m5_lockstep_bar_fuse_from(Some("off")));
        assert!(!m5_lockstep_bar_fuse_from(Some("2")));
        assert!(m5_lockstep_bar_fuse_from(Some("1")));
        assert!(m5_lockstep_bar_fuse_from(Some(" ON ")));
        assert!(m5_lockstep_bar_fuse_from(Some("true")));

        assert_eq!(m5_lockstep_bar_fuse_mode_from(None), 0);
        assert_eq!(m5_lockstep_bar_fuse_mode_from(Some("0")), 0);
        assert_eq!(m5_lockstep_bar_fuse_mode_from(Some("4")), 0);
        assert_eq!(m5_lockstep_bar_fuse_mode_from(Some("1")), 1);
        assert_eq!(m5_lockstep_bar_fuse_mode_from(Some("2")), 2);
        assert_eq!(m5_lockstep_bar_fuse_mode_from(Some(" SELECTIVE ")), 2);
        assert_eq!(m5_lockstep_bar_fuse_mode_from(Some("noncull")), 2);
        assert_eq!(m5_lockstep_bar_fuse_mode_from(Some("3")), 3);
        assert_eq!(m5_lockstep_bar_fuse_mode_from(Some("selective_hair")), 3);
    }
}

/// Opt-in elimination of synthetic `16,384`-iteration loop-watchdog `dx.op.discard(true)`
/// in Pixel Shaders that contain no guest discard (`WINMAC_M5_ABORT_NO_DISCARD=1`),
/// emitting zeroed `storeOutput` + `Ret` on the unreachable watchdog block so Metal AIR
/// compiles with `discards = false` (restoring Apple TBDR Early-Z / HSR fast-paths on
/// the many pipelines of tiled lighting and weathering). Default off.
pub(crate) fn m5_abort_no_discard() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_ABORT_NO_DISCARD").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_ABORT_NO_DISCARD=1: eliding synthetic loop-watchdog discard(true) on non-discarding Pixel Shaders"
            );
        }
        on
    })
}

/// Opt-in exact CFG forward-dataflow hazard-driven intra-wave LDS barrier placement in
/// `lockstep.rs` (`WINMAC_M5_LOCKSTEP_LDS=1`, compute only, default off).
pub(crate) fn m5_lockstep_lds() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_LOCKSTEP_LDS").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_LOCKSTEP_LDS=1: enabling exact CFG hazard-driven intra-wave LDS barriers in lockstep lowering"
            );
        }
        on
    })
}

/// Opt-in lowered compute `legacy_coil` threshold (`WINMAC_M5_COIL_LOW=1`, `P10-V6.5`):
/// lowers `COIL_MIN_LIVE_INSTS` from `10_000` to `2_500`. Default off.
pub(crate) fn m5_coil_low() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_COIL_LOW").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_COIL_LOW=1: lowering compute legacy_coil threshold to 2,500 live insts"
            );
        }
        on
    })
}

/// Opt-in `VIEW_STRIDES` (`t255`) entry-block LICM + adjacent same-condition
/// typed-buffer diamond coalescing (`WINMAC_M5_STRIDE_LICM=1`). Default off.
pub(crate) fn m5_stride_licm() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_STRIDE_LICM").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_STRIDE_LICM=1: hoisting entry-invariant VIEW_STRIDES loads and fusing same-condition typed-buffer diamonds"
            );
        }
        on
    })
}

/// Opt-in 1D/2D Pixel Shader descriptor waterfall elimination (`WINMAC_M5_PS_WATERFALL_OPT=1`):
/// collapses read-only PS descriptor waterfalls to single-shot `nonUniform = true`
/// fetches (using pre-computed coarse quad gradients + `sampleGrad.f32` for implicit-LOD
/// `sample.f32`). Default off.
pub(crate) fn m5_ps_waterfall() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_PS_WATERFALL_OPT").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_PS_WATERFALL_OPT=1: collapsing read-only 1D/2D PS descriptor waterfalls to nonUniform bindless fetches"
            );
        }
        on
    })
}

fn m5_waterfall_v2_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in Wave 5 `W5-5A` (`WINMAC_M5_WATERFALL_V2=1`) cross-stage Form-A/B/2D read-only
/// `waveReadLaneFirst` waterfall dissolution (`nonUniform = true` handles + pixel-only
/// `sample.f32 -> sampleGrad.f32`), `u32_bounds_with_threads` `EQ`/`NE` known-bits folding,
/// and seed-identity RDNA2 `v_movrels` select-chain pruning. Default off.
pub(crate) fn m5_waterfall_v2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_waterfall_v2_from(
            std::env::var("WINMAC_M5_WATERFALL_V2").ok().as_deref(),
        );
        if on {
            tracing::info!(
                "WINMAC_M5_WATERFALL_V2=1: enabling cross-stage Form-A/B/2D waterfall dissolution and EQ/NE mux pruning"
            );
        }
        on
    })
}

#[cfg(test)]
mod m5_waterfall_v2_tests {
    use super::m5_waterfall_v2_from;

    #[test]
    fn parses_m5_waterfall_v2_with_safe_off_default() {
        assert!(!m5_waterfall_v2_from(None));
        assert!(!m5_waterfall_v2_from(Some("")));
        assert!(!m5_waterfall_v2_from(Some("0")));
        assert!(!m5_waterfall_v2_from(Some("off")));
        assert!(!m5_waterfall_v2_from(Some("false")));
        assert!(!m5_waterfall_v2_from(Some("2")));
        assert!(m5_waterfall_v2_from(Some("1")));
        assert!(m5_waterfall_v2_from(Some(" ON ")));
        assert!(m5_waterfall_v2_from(Some("true")));
    }
}

fn m5_coil_all_from(value: Option<&str>) -> u8 {
    match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "leaf") => 1,
        Some("2" | "tree" | "all") => 2,
        Some("3" | "fanout" | "v3") => 3,
        Some("4" | "lowcs" | "v4") => 4,
        _ => 0,
    }
}

/// Opt-in Wave 6 `V10-2` (`WINMAC_M5_COIL_ALL=1|2`) strictly same-block local
/// `legacy_coil` across Pixel and Mesh shaders (`1` = single-use leaf, `2` = same-block
/// closed acyclic tree + carried chain). Default off.
pub(crate) fn m5_coil_all() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = m5_coil_all_from(std::env::var("WINMAC_M5_COIL_ALL").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_COIL_ALL: enabling strictly same-block local legacy_coil on PS/MS"
            );
        }
        mode
    })
}

fn m5_remat_cheap_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in Wave 6 `V10-3` (`WINMAC_M5_REMAT_CHEAP=1`) strictly-free (`-1` full live reg
/// at Peak BB, `0` new operands) cross-block rematerialisation of cheap ops across all
/// shader stages. Default off.
pub(crate) fn m5_remat_cheap() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_remat_cheap_from(std::env::var("WINMAC_M5_REMAT_CHEAP").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_M5_REMAT_CHEAP=1: enabling strictly-free Peak-BB cheap-op rematerialisation"
            );
        }
        on
    })
}

#[cfg(test)]
mod m5_v10_switch_tests {
    use super::{m5_coil_all_from, m5_remat_cheap_from};

    #[test]
    fn parses_m5_coil_all_and_remat_cheap_with_safe_off_defaults() {
        assert_eq!(m5_coil_all_from(None), 0);
        assert_eq!(m5_coil_all_from(Some("")), 0);
        assert_eq!(m5_coil_all_from(Some("0")), 0);
        assert_eq!(m5_coil_all_from(Some("5")), 0);
        assert_eq!(m5_coil_all_from(Some("1")), 1);
        assert_eq!(m5_coil_all_from(Some(" LEAF ")), 1);
        assert_eq!(m5_coil_all_from(Some("2")), 2);
        assert_eq!(m5_coil_all_from(Some("tree")), 2);
        assert_eq!(m5_coil_all_from(Some("ALL")), 2);
        assert_eq!(m5_coil_all_from(Some("3")), 3);
        assert_eq!(m5_coil_all_from(Some(" FANOUT ")), 3);
        assert_eq!(m5_coil_all_from(Some("v3")), 3);
        assert_eq!(m5_coil_all_from(Some("4")), 4);
        assert_eq!(m5_coil_all_from(Some(" LOWCS ")), 4);
        assert_eq!(m5_coil_all_from(Some("v4")), 4);

        assert!(!m5_remat_cheap_from(None));
        assert!(!m5_remat_cheap_from(Some("")));
        assert!(!m5_remat_cheap_from(Some("0")));
        assert!(!m5_remat_cheap_from(Some("off")));
        assert!(!m5_remat_cheap_from(Some("2")));
        assert!(m5_remat_cheap_from(Some("1")));
        assert!(m5_remat_cheap_from(Some(" ON ")));
        assert!(m5_remat_cheap_from(Some("true")));
    }
}

fn m5_material_ballot_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in Wave 6 `W6-2C` (`WINMAC_M5_MATERIAL_BALLOT=1`) proof-carrying Wave64
/// `@lockstep` 26-step material-ladder collapse for `[8, 8, 1]` compute shaders.
/// Default off (byte-identical baseline).
pub(crate) fn m5_material_ballot() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_material_ballot_from(std::env::var("WINMAC_M5_MATERIAL_BALLOT").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_M5_MATERIAL_BALLOT=1: enabling proof-carrying Wave64 material-ladder collapse"
            );
        }
        on
    })
}

#[cfg(test)]
mod m5_material_ballot_switch_tests {
    use super::m5_material_ballot_from;

    #[test]
    fn parses_m5_material_ballot_with_safe_off_default() {
        assert!(!m5_material_ballot_from(None));
        assert!(!m5_material_ballot_from(Some("")));
        assert!(!m5_material_ballot_from(Some("0")));
        assert!(!m5_material_ballot_from(Some("off")));
        assert!(!m5_material_ballot_from(Some("2")));
        assert!(m5_material_ballot_from(Some("1")));
        assert!(m5_material_ballot_from(Some(" ON ")));
        assert!(m5_material_ballot_from(Some("true")));
    }
}

fn m5_raw_coalesce_v2_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in Wave 7 `W7-2` (`WINMAC_M5_RAW_COALESCE_V2=1`) generalized contiguous RO
/// `rawBufferLoad` coalescing & dedup across Compute, Mesh, Pixel, and Vertex stages.
/// Default off (byte-identical baseline).
pub(crate) fn m5_raw_coalesce_v2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let req = m5_raw_coalesce_v2_from(std::env::var("WINMAC_M5_RAW_COALESCE_V2").ok().as_deref());
        let on = req && metal_bounds_off_apple10();
        if on {
            tracing::info!(
                "WINMAC_M5_RAW_COALESCE_V2=1: enabling generalized contiguous RO rawBufferLoad coalescing"
            );
        } else if req {
            tracing::warn!(
                "WINMAC_M5_RAW_COALESCE_V2=1 ignored: Metal IR bounds checks are ON (partial-OOB guard for M1–M4)"
            );
        }
        on
    })
}

fn m5_wrlf_opt_from(value: Option<&str>) -> u8 {
    match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true") => 1,
        Some("2" | "phi" | "v2") => 2,
        _ => 0,
    }
}

/// Opt-in Wave 7 `W7-3` (`1`) + Wave 8 `W8-WRLF-PHI` (`2`) (`WINMAC_M5_WRLF_OPT=1|2`):
/// `1` = 32-thread single-wave `WRLF(tid)` fold, wave-uniform `WRLF` elimination, same-BB
/// CSE & uniform-RHS commutation; `2` = mode `1` + lockstep uniform-loop `Phi` propagation
/// & `select(c, u, u) -> u` fold. Default off (byte-identical baseline).
pub(crate) fn m5_wrlf_opt() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = m5_wrlf_opt_from(std::env::var("WINMAC_M5_WRLF_OPT").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_WRLF_OPT: enabling 32-thread single-wave & waveReadLaneFirst optimization"
            );
        }
        mode
    })
}

#[cfg(test)]
mod m5_w7_raw_wrlf_switch_tests {
    use super::{m5_float_clean_from, m5_raw_coalesce_v2_from, m5_tgsm_color_from, m5_wrlf_opt_from};

    #[test]
    fn parses_m5_raw_coalesce_v2_and_wrlf_opt_with_safe_off_defaults() {
        assert!(!m5_raw_coalesce_v2_from(None));
        assert!(!m5_raw_coalesce_v2_from(Some("")));
        assert!(!m5_raw_coalesce_v2_from(Some("0")));
        assert!(!m5_raw_coalesce_v2_from(Some("2")));
        assert!(m5_raw_coalesce_v2_from(Some("1")));
        assert!(m5_raw_coalesce_v2_from(Some(" ON ")));
        assert!(m5_raw_coalesce_v2_from(Some("true")));

        assert_eq!(m5_wrlf_opt_from(None), 0);
        assert_eq!(m5_wrlf_opt_from(Some("")), 0);
        assert_eq!(m5_wrlf_opt_from(Some("0")), 0);
        assert_eq!(m5_wrlf_opt_from(Some("3")), 0);
        assert_eq!(m5_wrlf_opt_from(Some("1")), 1);
        assert_eq!(m5_wrlf_opt_from(Some(" ON ")), 1);
        assert_eq!(m5_wrlf_opt_from(Some("true")), 1);
        assert_eq!(m5_wrlf_opt_from(Some("2")), 2);
        assert_eq!(m5_wrlf_opt_from(Some(" PHI ")), 2);
        assert_eq!(m5_wrlf_opt_from(Some("v2")), 2);

        assert_eq!(m5_float_clean_from(Some("9")), 9);
        assert_eq!(m5_float_clean_from(Some("round")), 9);
        assert_eq!(m5_tgsm_color_from(Some("7")), 7);
        assert_eq!(m5_tgsm_color_from(Some("coexist32")), 7);
    }
}

fn m5_norm_class_opt_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in 0-ULP split-scale `UNORM2/8/10` + `SNORM16` normalization and FP32
/// `v_cmp_class_f32` masks `516|504` lowering (`WINMAC_M5_NORM_CLASS_OPT=1`).
/// Default off (byte-identical baseline; cleanly keyed in `shader_cache::translation_build`).
pub(crate) fn m5_norm_class_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_norm_class_opt_from(std::env::var("WINMAC_M5_NORM_CLASS_OPT").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_M5_NORM_CLASS_OPT=1: enabling 0-ULP UNORM2/8/10, SNORM16, and FP32 class 516|504 lowering"
            );
        }
        on
    })
}

#[cfg(test)]
mod m5_norm_class_opt_switch_tests {
    use super::m5_norm_class_opt_from;

    #[test]
    fn parses_m5_norm_class_opt_with_safe_off_default() {
        assert!(!m5_norm_class_opt_from(None));
        assert!(!m5_norm_class_opt_from(Some("")));
        assert!(!m5_norm_class_opt_from(Some("0")));
        assert!(!m5_norm_class_opt_from(Some("off")));
        assert!(!m5_norm_class_opt_from(Some("2")));
        assert!(m5_norm_class_opt_from(Some("1")));
        assert!(m5_norm_class_opt_from(Some(" ON ")));
        assert!(m5_norm_class_opt_from(Some("true")));
    }
}

fn m5_opt_gvn_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in 0-ULP split-domain `LOADS` invalidation and read-only cross-BB SRV GVN
/// (`WINMAC_M5_OPT_GVN=1`). Default off (byte-identical baseline; cleanly keyed in
/// `shader_cache::translation_build`).
pub(crate) fn m5_opt_gvn() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_opt_gvn_from(std::env::var("WINMAC_M5_OPT_GVN").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_M5_OPT_GVN=1: enabling 0-ULP split-domain LOADS invalidation and RO cross-BB SRV GVN"
            );
        }
        on
    })
}

fn m5_flush_prod_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in 0-ULP flushed/nonneg producer propagation and dead `trig_turns`
/// zero-select removal (`WINMAC_M5_FLUSH_PROD=1`). Default off (byte-identical
/// baseline; cleanly keyed in `shader_cache::translation_build`).
pub(crate) fn m5_flush_prod() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_flush_prod_from(std::env::var("WINMAC_M5_FLUSH_PROD").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_M5_FLUSH_PROD=1: enabling 0-ULP flushed/nonneg producer propagation and dead trig_turns select removal"
            );
        }
        on
    })
}

fn m5_fc_chain_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in narrow 0-ULP sign-preserving intermediate `ftz` elision in
/// `max_min_sz -> ftz(F32Sign) -> max_min_sz` chains ending in a final flush
/// (`WINMAC_M5_FC_CHAIN=0|1`), only in the compute programs the title profile
/// lists (`[compute] fc_chain`). Default off; cleanly keyed in `shader_cache`.
pub(crate) fn m5_fc_chain() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_fc_chain_from(std::env::var("WINMAC_M5_FC_CHAIN").ok().as_deref());
        if on {
            tracing::info!(
                programs = crate::title_programs::lists().fc_chain.len(),
                "WINMAC_M5_FC_CHAIN=1: 0-ULP intermediate ftz elision in the programs the title profile lists"
            );
        }
        on
    })
}

fn m5_tgsm_dup_fix_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in pre-coloring bidirectional bitcast deduplication in `tgsm_spill`
/// (`WINMAC_M5_TGSM_DUP_FIX=0|1`). Default off; cleanly keyed in `shader_cache`.
pub(crate) fn m5_tgsm_dup_fix() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_tgsm_dup_fix_from(std::env::var("WINMAC_M5_TGSM_DUP_FIX").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_M5_TGSM_DUP_FIX=1: enabling pre-coloring bidirectional TGSM bitcast dedup"
            );
        }
        on
    })
}

fn bool_switch_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Upstream `852a73c6` opt-in (`WINMAC_METAL_ZERO_GROUP_SKIP=0|1`, default off):
/// a compute dispatch with any 0 group dimension runs nothing, ends no render pass,
/// and opens no compute encoder.
pub(crate) fn metal_zero_group_skip() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = bool_switch_from(std::env::var("WINMAC_METAL_ZERO_GROUP_SKIP").ok().as_deref());
        if on {
            tracing::info!(
                target: "winmac_gpu::metal",
                "WINMAC_METAL_ZERO_GROUP_SKIP=1: 0-group compute dispatches end no pass and take no encoder"
            );
        }
        on
    })
}

fn m4_defer_clears_heap_mode_from(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    }
}

/// Staged `PoolHeap` byte-span clear conflict & `R13` batch overlap switch
/// (`WINMAC_M4_DEFER_CLEARS_HEAP=0|1|2`, default `0` = count-only, 100% B.3b behavior):
/// - `0`: count-only (4-way conflict + `R13` heap overlap counters)
/// - `1`: additive `PoolHeap` span flush + `R13` batch split
/// - `2`: `PoolHeap` span replaces VA heuristic when both textures lie in `PoolHeap` + `R13` split
pub(crate) fn m4_defer_clears_heap_mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = m4_defer_clears_heap_mode_from(
            std::env::var("WINMAC_M4_DEFER_CLEARS_HEAP").ok().as_deref(),
        );
        if mode != 0 {
            tracing::info!(
                target: "winmac_gpu::metal",
                mode,
                "WINMAC_M4_DEFER_CLEARS_HEAP: stage mode (0=count-only, 1=add-heap, 2=replace-pool-va)"
            );
        }
        mode
    })
}

/// Opt-in `PengVIn` 2-class aliased Pool-UAV discard diagnostics (`WINMAC_ALIAS_UAV_DISCARD_DIAG=0|1`, default off).
/// Completely decoupled from `WINMAC_TBDR_DISCARD_OPT`.
pub(crate) fn alias_uav_discard_diag() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = bool_switch_from(std::env::var("WINMAC_ALIAS_UAV_DISCARD_DIAG").ok().as_deref());
        if on {
            tracing::info!(
                target: "winmac_gpu::metal",
                "WINMAC_ALIAS_UAV_DISCARD_DIAG=1: tracking PengVIn 2-class aliased Pool-UAV discard->use sequences"
            );
        }
        on
    })
}

fn alias_uav_discard_zero_from(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1") => 1,
        Some("2") => 2,
        Some("3") => 3,
        _ => 0,
    }
}

/// Opt-in `PengVIn` 2-class aliased Pool-UAV zero-on-discard bitmask (`WINMAC_ALIAS_UAV_DISCARD_ZERO=0|1|2|3`, default `0`):
/// bit 0 (`1`) = `RGBA16Float 4-mip 2D UAV`, bit 1 (`2`) = `RG11B10Float 1-mip <=960x540 2D UAV`.
/// Never accepts `all`; completely decoupled from `WINMAC_TBDR_DISCARD_OPT`.
pub(crate) fn alias_uav_discard_zero() -> u8 {
    static MASK: OnceLock<u8> = OnceLock::new();
    *MASK.get_or_init(|| {
        let mask = alias_uav_discard_zero_from(
            std::env::var("WINMAC_ALIAS_UAV_DISCARD_ZERO").ok().as_deref(),
        );
        if mask != 0 {
            tracing::info!(
                target: "winmac_gpu::metal",
                mask,
                "WINMAC_ALIAS_UAV_DISCARD_ZERO: zeroing PengVIn aliased Pool-UAV classes on discard (1=rgba16f_m4, 2=rg11b10f_q1, 3=both)"
            );
        }
        mask
    })
}

/// Opt-in one-shot `INFO` shader cache path map log (`WINMAC_SHADER_CACHE_MAP_LOG=0|1`, default off).
/// Logs each unique `(guest_hash, stage, cache_path, dxil_b3)` mapping once at `INFO` even without `diagnostics`.
pub(crate) fn shader_cache_map_log() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = bool_switch_from(std::env::var("WINMAC_SHADER_CACHE_MAP_LOG").ok().as_deref());
        if on {
            tracing::info!(
                target: "winmac_gpu::metal",
                "WINMAC_SHADER_CACHE_MAP_LOG=1: logging one-shot INFO guest->cache path mappings"
            );
        }
        on
    })
}

/// Opt-in 7-class TLAS unchanged diagnostic counter (`WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG=0|1`, default off, zero skipping).
pub(crate) fn metal_rt_tlas_unchanged_diag() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = bool_switch_from(
            std::env::var("WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG").ok().as_deref(),
        );
        if on {
            tracing::info!(
                target: "winmac_gpu::metal",
                "WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG=1: enabling 7-class TLAS unchanged diagnostic counters (no skip)"
            );
        }
        on
    })
}

/// Opt-in `OMSetDepthBounds` draw-side diagnostic counter (`WINMAC_DEPTH_BOUNDS_DIAG=0|1`, default off, zero behavior change).
pub(crate) fn depth_bounds_diag() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = bool_switch_from(std::env::var("WINMAC_DEPTH_BOUNDS_DIAG").ok().as_deref());
        if on {
            tracing::info!(
                target: "winmac_gpu::metal",
                "WINMAC_DEPTH_BOUNDS_DIAG=1: counting draws under active non-[0,1] OMSetDepthBounds (diagnostic only)"
            );
        }
        on
    })
}

/// Opt-in `DepthTwin` real UAV write/clear/sync usage diagnostic counter (`WINMAC_DEPTH_TWIN_DIAG=0|1`, default off).
pub(crate) fn depth_twin_diag() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = bool_switch_from(std::env::var("WINMAC_DEPTH_TWIN_DIAG").ok().as_deref());
        if on {
            tracing::info!(
                target: "winmac_gpu::metal",
                "WINMAC_DEPTH_TWIN_DIAG=1: counting distinct DepthTwins with real UAV writes/clears/syncs"
            );
        }
        on
    })
}

/// `WINMAC_DEPTH_TWIN_LAZY=1` (off unless set): a depth/stencil texture's writable twin is made when a list first binds a
/// slot with an unordered view of it, or clears one, and not when the title writes such a view into a heap.
pub(crate) fn depth_twin_lazy() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = bool_switch_from(std::env::var("WINMAC_DEPTH_TWIN_LAZY").ok().as_deref());
        if on {
            tracing::info!(
                target: "winmac_gpu::metal",
                "WINMAC_DEPTH_TWIN_LAZY=1: a depth texture's writable twin is made at its first use by a list, not at the writing of its view"
            );
        }
        on
    })
}

/// Opt-in `4fb41636:cut` pre-cut producer classification diagnostic counter (`WINMAC_DRAIN_SCOPE_DIAG=0|1`, default off, zero cuts skipped).
pub(crate) fn drain_scope_diag() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = bool_switch_from(std::env::var("WINMAC_DRAIN_SCOPE_DIAG").ok().as_deref());
        if on {
            tracing::info!(
                target: "winmac_gpu::metal",
                "WINMAC_DRAIN_SCOPE_DIAG=1: classifying 4fb41636:cut reasons (diagnostic only, no cuts skipped)"
            );
        }
        on
    })
}

#[cfg(test)]
mod m5_v13_opt_switch_tests {
    use super::{
        alias_uav_discard_zero_from, bool_switch_from, m4_defer_clears_heap_mode_from,
        m5_fc_chain_from, m5_flush_prod_from, m5_opt_gvn_from, m5_tgsm_dup_fix_from,
    };

    #[test]
    fn parses_m5_opt_gvn_and_flush_prod_with_safe_off_default() {
        for parse in [
            m5_opt_gvn_from,
            m5_flush_prod_from,
            m5_fc_chain_from,
            m5_tgsm_dup_fix_from,
            bool_switch_from,
        ] {
            assert!(!parse(None));
            assert!(!parse(Some("")));
            assert!(!parse(Some("0")));
            assert!(!parse(Some("off")));
            assert!(!parse(Some("2")));
            assert!(parse(Some("1")));
            assert!(parse(Some(" ON ")));
            assert!(parse(Some("true")));
        }
        assert_eq!(m4_defer_clears_heap_mode_from(None), 0);
        assert_eq!(m4_defer_clears_heap_mode_from(Some("0")), 0);
        assert_eq!(m4_defer_clears_heap_mode_from(Some("1")), 1);
        assert_eq!(m4_defer_clears_heap_mode_from(Some("2")), 2);
        assert_eq!(m4_defer_clears_heap_mode_from(Some("3")), 0);
        assert_eq!(alias_uav_discard_zero_from(None), 0);
        assert_eq!(alias_uav_discard_zero_from(Some("0")), 0);
        assert_eq!(alias_uav_discard_zero_from(Some("1")), 1);
        assert_eq!(alias_uav_discard_zero_from(Some("2")), 2);
        assert_eq!(alias_uav_discard_zero_from(Some("3")), 3);
        assert_eq!(alias_uav_discard_zero_from(Some("all")), 0);
    }
}

fn m5_lazy_mat_sink_v2_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in Wave 4 `W4-6B` (`WINMAC_M5_LAZY_MAT_SINK_V2=1`) generalized table-mux
/// materialization across BOTH loop and non-loop blocks (`W <= 32` wide material layers,
/// per-chain predicate tracing ignoring unrelated `icmp eq` users, recursive `Add`/disjoint-`Or`
/// + bare-`base` Row-0 address canonicalization, and zero-branch in-place dynamic materialization
/// for `u32_bounds`-bounded LUTs such as `8 x float3` `UMin(7, x)` tables).
/// Never touches handles (`createHandle*`/`annotateHandle`). Default off.
pub(crate) fn m5_lazy_mat_sink_v2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_lazy_mat_sink_v2_from(
            std::env::var("WINMAC_M5_LAZY_MAT_SINK_V2").ok().as_deref(),
        );
        if on {
            tracing::info!(
                "WINMAC_M5_LAZY_MAT_SINK_V2=1: enabling non-loop + wide-layer (W<=32) + zero-branch in-place LUT lazy material sinking"
            );
        }
        on
    })
}

#[cfg(test)]
mod m5_lazy_mat_sink_v2_tests {
    use super::m5_lazy_mat_sink_v2_from;

    #[test]
    fn parses_m5_lazy_mat_sink_v2_with_safe_off_default() {
        assert!(!m5_lazy_mat_sink_v2_from(None));
        assert!(!m5_lazy_mat_sink_v2_from(Some("")));
        assert!(!m5_lazy_mat_sink_v2_from(Some("0")));
        assert!(!m5_lazy_mat_sink_v2_from(Some("off")));
        assert!(!m5_lazy_mat_sink_v2_from(Some("false")));
        assert!(m5_lazy_mat_sink_v2_from(Some("1")));
        assert!(m5_lazy_mat_sink_v2_from(Some("on")));
        assert!(m5_lazy_mat_sink_v2_from(Some("true")));
    }
}

/// Opt-in LLVM 3.7 bitcode M5 re-optimisation of non-`STAT` compute shader
/// replacements (`WINMAC_M5_CODEX_REOPT=1`). Default off.
pub(crate) fn m5_codex_reopt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_CODEX_REOPT").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_CODEX_REOPT=1: re-optimising non-STAT compute shader replacements with M5 compiler passes"
            );
        }
        on
    })
}

fn m5_codex_reopt_v2_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true")
    )
}

/// Opt-in Wave 5 `W5-1` (`WINMAC_M5_CODEX_REOPT_V2=1`): upgrades `WINMAC_M5_CODEX_REOPT=1`
/// on all replacements of compute programs (`.compute.dxil`) without the `STAT` part to run `stride_licm`, `lazy_mat_sink_v2`,
/// `remat_ro(4)`, and terminal `low_or_opt(>=1)`. Default off.
pub(crate) fn m5_codex_reopt_v2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = m5_codex_reopt_v2_from(
            std::env::var("WINMAC_M5_CODEX_REOPT_V2").ok().as_deref(),
        );
        if on {
            tracing::info!(
                "WINMAC_M5_CODEX_REOPT_V2=1: upgrading the compute replacements' reoptimization with stride_licm, lazy_mat_sink_v2, remat_ro=4, and low_or"
            );
        }
        on
    })
}

fn m5_raw_or_from(value: Option<&str>) -> u8 {
    match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "compute") => 1,
        Some("2" | "all" | "ps") => 2,
        _ => 0,
    }
}

/// Opt-in Wave 5 `W5-1` (`WINMAC_M5_RAW_OR=1|2`): terminal known-zero-bits `Add -> Or`
/// byte-offset canonicalization for aligned scalar RO `rawBufferLoad.{f32,i32}` (`1` = compute
/// only, `2` = all stages incl. Pixel/Mesh/Vertex). Runs strictly after `wide_window_v2`,
/// `remat_ro`, and `tgsm_spill`. Default off.
pub(crate) fn m5_raw_or() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = m5_raw_or_from(std::env::var("WINMAC_M5_RAW_OR").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_RAW_OR: enabling terminal known-zero-bits Add->Or canonicalization on scalar RO rawBufferLoads"
            );
        }
        mode
    })
}

/// Opt-in high-pressure lazy material-table RO data-load sinking + dynamic
/// table-mux loop materialization (`WINMAC_M5_LAZY_MAT_SINK=1`, Wave 3 `W3-6A`).
/// Never touches handles (`createHandle*`/`annotateHandle`). Default off.
pub(crate) fn m5_lazy_mat_sink() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_M5_LAZY_MAT_SINK").ok().as_deref(), false);
        if on {
            tracing::info!(
                "WINMAC_M5_LAZY_MAT_SINK=1: enabling dynamic table-mux loop materialization and conditional RO data-load sinking"
            );
        }
        on
    })
}

fn m5_gather_opt_from(value: Option<&str>, bounds_off: bool) -> u8 {
    match value.map(str::trim) {
        Some("1" | "on" | "true" | "bool") => 1,
        Some("2" | "all" | "wide") => {
            if bounds_off {
                2
            } else {
                1
            }
        }
        Some("3" | "zero" | "sky") => {
            if bounds_off {
                3
            } else {
                4
            }
        }
        Some("5" | "licm" | "v5") => {
            if bounds_off {
                5
            } else {
                6
            }
        }
        _ => 0,
    }
}

/// Opt-in volumetric boolean/diamond-phi collapse (`1`),
/// control-flow-equivalent cross-block RO `float4` coalescing (`2`, automatically
/// degraded to `1` whenever Metal bounds checks are ON), and empty-density
/// zero-edge jump-threading (`3` bounds-off / `4` bounds-on) (`WINMAC_M5_GATHER_OPT=1|2|3`,
/// Wave 3 `W3-6B` + Wave 4 `W4-3`). Default off.
pub(crate) fn m5_gather_opt() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let raw = std::env::var("WINMAC_M5_GATHER_OPT").ok();
        let bounds_off = metal_bounds_off_apple10();
        let mode = m5_gather_opt_from(raw.as_deref(), bounds_off);
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_M5_GATHER_OPT: enabling disjunctive select/diamond-phi collapse, zero-edge jump-threading, and post-dom RO float4 coalescing"
            );
        }
        let requested = m5_gather_opt_from(raw.as_deref(), true);
        if matches!(requested, 2 | 3 | 5) && !bounds_off {
            tracing::warn!(
                requested,
                effective = mode,
                "WINMAC_M5_GATHER_OPT degraded (no cross-block float4 coalescing) because Metal bounds checks are ON"
            );
        }
        mode
    })
}

#[cfg(test)]
mod m5_compiler_v2_tests {
    use super::{
        lockstep_ro_from, m5_addr_wide_v2_from, m5_codex_reopt_v2_from, m5_float_clean_from,
        m5_gather_opt_from, m5_light_descalar_from, m5_narrow16_from, m5_raw_or_from,
        m5_remat_ro_from, m5_tgsm_color_from, m5_tgsm_spill_from, m5_wide_window_from,
        metal_bounds_off_apple10_from,
    };

    #[test]
    fn metal_bounds_off_apple10_mirrors_bridge_precedence() {
        // Default on Apple 10 (both unset): bounds OFF.
        assert!(metal_bounds_off_apple10_from(None, None));
        // Exact string compare on WINMAC_METAL_BOUNDS (no trim, matching C strcmp).
        assert!(metal_bounds_off_apple10_from(None, Some("0")));
        assert!(!metal_bounds_off_apple10_from(None, Some("1")));
        assert!(!metal_bounds_off_apple10_from(None, Some(" 0 ")));
        // WINMAC_METAL_IR_FLAGS overrides WINMAC_METAL_BOUNDS via bit 0.
        assert!(metal_bounds_off_apple10_from(Some("0x696"), Some("1")));
        assert!(!metal_bounds_off_apple10_from(Some("0x697"), Some("0")));
        assert!(metal_bounds_off_apple10_from(Some("0"), Some("1")));
        assert!(!metal_bounds_off_apple10_from(Some("1"), Some("0")));
        assert!(metal_bounds_off_apple10_from(Some("010"), Some("1"))); // octal 8 -> bit 0 clear
        assert!(!metal_bounds_off_apple10_from(Some("011"), Some("0"))); // octal 9 -> bit 0 set
        // Empty IR_FLAGS falls through to WINMAC_METAL_BOUNDS; malformed conservatively returns false.
        assert!(metal_bounds_off_apple10_from(Some(""), Some("0")));
        assert!(!metal_bounds_off_apple10_from(Some("bogus"), Some("0")));
    }

    #[test]
    fn m5_wide_window_parses_and_respects_bounds_gate() {
        assert_eq!(m5_wide_window_from(None, true), 0);
        assert_eq!(m5_wide_window_from(Some("0"), true), 0);
        assert_eq!(m5_wide_window_from(Some("1"), true), 8);
        assert_eq!(m5_wide_window_from(Some("on"), true), 8);
        assert_eq!(m5_wide_window_from(Some("12"), true), 12);
        assert_eq!(m5_wide_window_from(Some("32"), true), 32);
        assert_eq!(m5_wide_window_from(Some("33"), true), 0);
        // Suppressed whenever bounds checks are ON.
        assert_eq!(m5_wide_window_from(Some("1"), false), 0);
        assert_eq!(m5_wide_window_from(Some("8"), false), 0);
    }

    #[test]
    fn m5_remat_ro_and_lockstep_ro_parse_all_modes() {
        assert_eq!(m5_remat_ro_from(None), 0);
        assert_eq!(m5_remat_ro_from(Some("0")), 0);
        assert_eq!(m5_remat_ro_from(Some("1")), 1);
        assert_eq!(m5_remat_ro_from(Some("auto")), 1);
        assert_eq!(m5_remat_ro_from(Some("2")), 2);
        assert_eq!(m5_remat_ro_from(Some("all")), 2);
        assert_eq!(m5_remat_ro_from(Some("3")), 3);
        assert_eq!(m5_remat_ro_from(Some("loopfree")), 3);
        assert_eq!(m5_remat_ro_from(Some("4")), 4);
        assert_eq!(m5_remat_ro_from(Some("ps")), 4);
        assert_eq!(m5_remat_ro_from(Some("cbv")), 4);

        assert_eq!(lockstep_ro_from(None), 0);
        assert_eq!(lockstep_ro_from(Some("1")), 1);
        assert_eq!(lockstep_ro_from(Some("2")), 2);
        assert_eq!(lockstep_ro_from(Some("3")), 3);
        assert_eq!(lockstep_ro_from(Some("srv")), 3);
        assert_eq!(lockstep_ro_from(Some("4")), 4);
        assert_eq!(lockstep_ro_from(Some("srv-all")), 4);

        assert_eq!(m5_narrow16_from(None), 0);
        assert_eq!(m5_narrow16_from(Some("0")), 0);
        assert_eq!(m5_narrow16_from(Some("1")), 1);
        assert_eq!(m5_narrow16_from(Some("nonan")), 1);
        assert_eq!(m5_narrow16_from(Some("strict")), 1);
        assert_eq!(m5_narrow16_from(Some("2")), 2);
        assert_eq!(m5_narrow16_from(Some("safe")), 2);
        assert_eq!(m5_narrow16_from(Some("auto")), 2);
        assert_eq!(m5_narrow16_from(Some("3")), 3);
        assert_eq!(m5_narrow16_from(Some("all")), 3);
        assert_eq!(m5_narrow16_from(Some("force")), 3);
        assert_eq!(m5_narrow16_from(Some("4")), 4);
        assert_eq!(m5_narrow16_from(Some("stage")), 4);
        assert_eq!(m5_narrow16_from(Some("ps-uncapped")), 4);
        assert_eq!(m5_narrow16_from(Some("5")), 5);
        assert_eq!(m5_narrow16_from(Some("dense")), 5);
        assert_eq!(m5_narrow16_from(Some("v5")), 5);

        assert_eq!(m5_float_clean_from(None), 0);
        assert_eq!(m5_float_clean_from(Some("1")), 1);
        assert_eq!(m5_float_clean_from(Some("2")), 2);
        assert_eq!(m5_float_clean_from(Some("lmul")), 2);
        assert_eq!(m5_float_clean_from(Some("3")), 3);
        assert_eq!(m5_float_clean_from(Some("skin")), 3);
        assert_eq!(m5_float_clean_from(Some("4")), 4);
        assert_eq!(m5_float_clean_from(Some("rsqrt")), 4);
        assert_eq!(m5_float_clean_from(Some("soz")), 4);
        assert_eq!(m5_float_clean_from(Some("5")), 5);
        assert_eq!(m5_float_clean_from(Some("skin2")), 5);
        assert_eq!(m5_float_clean_from(Some("unorm8")), 5);
        assert_eq!(m5_float_clean_from(Some("grid")), 5);
        assert_eq!(m5_float_clean_from(Some("v5")), 5);
        assert_eq!(m5_float_clean_from(Some("6")), 6);
        assert_eq!(m5_float_clean_from(Some("shield")), 6);
        assert_eq!(m5_float_clean_from(Some("v6")), 6);
        assert_eq!(m5_float_clean_from(Some("7")), 7);
        assert_eq!(m5_float_clean_from(Some("dom")), 7);
        assert_eq!(m5_float_clean_from(Some("v7")), 7);
        assert_eq!(m5_float_clean_from(Some("8")), 8);
        assert_eq!(m5_float_clean_from(Some("fma")), 8);
        assert_eq!(m5_float_clean_from(Some("v8")), 8);

        assert_eq!(m5_light_descalar_from(None), 0);
        assert_eq!(m5_light_descalar_from(Some("1")), 1);
        assert_eq!(m5_light_descalar_from(Some("2")), 2);
        assert_eq!(m5_light_descalar_from(Some("textured")), 2);
        assert_eq!(m5_light_descalar_from(Some("3")), 3);
        assert_eq!(m5_light_descalar_from(Some("pixel")), 3);
        assert_eq!(m5_light_descalar_from(Some("ps")), 3);

        assert_eq!(m5_tgsm_spill_from(None), 0);
        assert_eq!(m5_tgsm_spill_from(Some("0")), 0);
        assert_eq!(m5_tgsm_spill_from(Some("1")), 48);
        assert_eq!(m5_tgsm_spill_from(Some("32")), 32);
        assert_eq!(m5_tgsm_spill_from(Some("64")), 64);
        assert_eq!(m5_tgsm_spill_from(Some("80")), 80);
        assert_eq!(m5_tgsm_spill_from(Some("96")), 96);
        assert_eq!(m5_tgsm_spill_from(Some("97")), 0);

        assert_eq!(m5_tgsm_color_from(None), 0);
        assert_eq!(m5_tgsm_color_from(Some("0")), 0);
        assert_eq!(m5_tgsm_color_from(Some("1")), 1);
        assert_eq!(m5_tgsm_color_from(Some("color")), 1);
        assert_eq!(m5_tgsm_color_from(Some("2")), 2);
        assert_eq!(m5_tgsm_color_from(Some("loop")), 2);
        assert_eq!(m5_tgsm_color_from(Some("3")), 3);
        assert_eq!(m5_tgsm_color_from(Some("w64")), 3);
        assert_eq!(m5_tgsm_color_from(Some("compact")), 3);
        assert_eq!(m5_tgsm_color_from(Some("4")), 4);
        assert_eq!(m5_tgsm_color_from(Some("snap")), 4);
        assert_eq!(m5_tgsm_color_from(Some("g47")), 4);
        assert_eq!(m5_tgsm_color_from(Some("5")), 5);
        assert_eq!(m5_tgsm_color_from(Some("inloop")), 5);
        assert_eq!(m5_tgsm_color_from(Some("v5")), 5);
        assert_eq!(m5_tgsm_color_from(Some("6")), 6);
        assert_eq!(m5_tgsm_color_from(Some("coexist")), 6);
        assert_eq!(m5_tgsm_color_from(Some("v6")), 6);

        assert!(!m5_addr_wide_v2_from(None, true));
        assert!(!m5_addr_wide_v2_from(Some("0"), true));
        assert!(m5_addr_wide_v2_from(Some("1"), true));
        assert!(!m5_addr_wide_v2_from(Some("1"), false));

        assert_eq!(m5_gather_opt_from(None, true), 0);
        assert_eq!(m5_gather_opt_from(Some("0"), true), 0);
        assert_eq!(m5_gather_opt_from(Some("1"), true), 1);
        assert_eq!(m5_gather_opt_from(Some("bool"), false), 1);
        assert_eq!(m5_gather_opt_from(Some("2"), true), 2);
        assert_eq!(m5_gather_opt_from(Some("wide"), true), 2);
        assert_eq!(m5_gather_opt_from(Some("2"), false), 1);
        assert_eq!(m5_gather_opt_from(Some("3"), true), 3);
        assert_eq!(m5_gather_opt_from(Some("zero"), true), 3);
        assert_eq!(m5_gather_opt_from(Some("3"), false), 4);
        assert_eq!(m5_gather_opt_from(Some("5"), true), 5);
        assert_eq!(m5_gather_opt_from(Some("licm"), true), 5);
        assert_eq!(m5_gather_opt_from(Some("v5"), false), 6);

        assert!(!m5_codex_reopt_v2_from(None));
        assert!(!m5_codex_reopt_v2_from(Some("0")));
        assert!(m5_codex_reopt_v2_from(Some("1")));
        assert!(m5_codex_reopt_v2_from(Some("on")));
        assert!(m5_codex_reopt_v2_from(Some("true")));

        assert_eq!(m5_raw_or_from(None), 0);
        assert_eq!(m5_raw_or_from(Some("0")), 0);
        assert_eq!(m5_raw_or_from(Some("1")), 1);
        assert_eq!(m5_raw_or_from(Some("compute")), 1);
        assert_eq!(m5_raw_or_from(Some("2")), 2);
        assert_eq!(m5_raw_or_from(Some("all")), 2);
        assert_eq!(m5_raw_or_from(Some("ps")), 2);

        assert!(!super::setting(None, false));
        assert!(super::setting(Some("1"), false));
        assert!(!super::setting(Some("0"), false));
    }
}

/// Split reciprocal for exact UNORM/SNORM decoding. Opt in independently
/// of the half conversion so a warm shader comparison can isolate either.
pub(crate) fn norm_split() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_NORM_SPLIT").ok().as_deref(), false);
        if on {
            tracing::info!("WINMAC_NORM_SPLIT=1: split reciprocal for normalized integer loads");
        }
        on
    })
}

/// Keep the existing host conversion override authoritative if both
/// switches were requested. Host conversion has different rounding rules.
pub(crate) fn f16_rne() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !f16_host() && setting(std::env::var("WINMAC_F16_RNE").ok().as_deref(), false);
        if on {
            tracing::info!("WINMAC_F16_RNE=1: compact round-to-nearest-even half conversion");
        }
        on
    })
}

/// Whether quad
/// permutations in pixel and mesh programs that swap lanes across X, Y or
/// the diagonal, read one lane or none are one quad operation instead of
/// four quad reads and a select
/// (`winmac_shader::emit::Options::quad_swap`, `lower::quad_swap` there):
/// only with `WINMAC_QUAD_SWAP=1`. Exact.
pub(crate) fn quad_swap() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = setting(std::env::var("WINMAC_QUAD_SWAP").ok().as_deref(), false);
        if on {
            tracing::info!("WINMAC_QUAD_SWAP=1: quad swaps and broadcasts are one quad operation");
        }
        on
    })
}

/// `WINMAC_DISPATCH_CLAMPS`'s rule: on only for `1`.
fn dispatch_rule(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// Whether view heaps' censuses (`crate::bindless::Viewed`) take their lock
/// less (`crate::census_fast`): the ranges a heap's unordered views write
/// are kept apart and their answer kept until they change, so a list's
/// heap-writing draws no longer walk every range of the census under its
/// lock at each barrier, and a heap sync enters the slots of a pass a batch
/// at a time, not one lock a slot. Only with `WINMAC_CENSUS_FAST=1`, read
/// once (at the first view heap). What a slot shows, what a submission
/// refreshes and what widened views get stay as they are.
pub(crate) fn census_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = census_rule(std::env::var("WINMAC_CENSUS_FAST").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_CENSUS_FAST=1: view heap censuses keep their unordered ranges apart with a kept answer, and heap syncs enter their slots in batches"
            );
        }
        on
    })
}

/// `WINMAC_CENSUS_FAST`'s rule: on only for `1`.
fn census_rule(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// Whether a submission's refresh of a buffer
/// range none of whose pages the title wrote since the host copy took them
/// is left out (`WINMAC_SYNC_EPOCH=1`, `crate::shadow::Shadow::synced`):
/// `Shadow::update` would copy nothing there, and asking costs the copy's
/// locks and a place in the submission's batch. Off (unset, `0`, or
/// anything else): every request is refreshed, as before. Nothing with
/// `WINMAC_FLIGHTS=1`, where refreshes are asked for while the submission
/// before still runs and its copy-back can still change title memory.
///
/// mac: `WINMAC_AB=WINMAC_SYNC_EPOCH` (`crate::ab`) flips it per range
/// asked; refused with `WINMAC_FLIGHTS=1` ([`ab_blocked`]).
pub(crate) fn sync_epoch(flights: impl FnOnce() -> bool) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let a = *ON.get_or_init(|| {
        let asked = epoch(std::env::var("WINMAC_SYNC_EPOCH").ok().as_deref());
        let on = asked && !flights();
        if on {
            tracing::info!(
                "WINMAC_SYNC_EPOCH=1: a refresh of a buffer range no page of changed since the copy took it is left out"
            );
        } else if asked {
            tracing::warn!("WINMAC_SYNC_EPOCH=1 does nothing with WINMAC_FLIGHTS=1");
        }
        on
    });
    crate::ab::flag("WINMAC_SYNC_EPOCH", a, |v| epoch(Some(v)))
}

/// [`sync_epoch`]'s rule: `1` turns it on; every other value leaves it off.
fn epoch(value: Option<&str>) -> bool {
    setting(value, false)
}

/// `WINMAC_TEXTURE_WORKERS`'s rule
/// (`crate::texture`'s worker threads): a count of 2 or more, at most the
/// CPUs, asks for that many; anything else (and unset) leaves the quarter
/// of the CPUs, four at most, as before. `None` where that is fewer than
/// two: the work runs on the submitting thread.
pub(crate) fn texture_workers(value: Option<&str>, cpus: usize) -> Option<usize> {
    let threads = match value.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(asked) if asked >= 2 => asked.min(cpus.max(1)),
        _ => (cpus / 4).clamp(1, 4),
    };
    (threads >= 2).then_some(threads)
}

/// Whether a heap sync pass also holds the census updates of the slots
/// `HostHeap::mirror` and `HostHeap::make_null` make in it, and enters them
/// a batch at a time (`crate::bindless::Pass`, `crate::census_fast::Hold`)
/// instead of one census lock a slot. Only with `WINMAC_CENSUS_BATCH=1`
/// and `WINMAC_CENSUS_FAST=1` (whose tickets keep a slot's last making),
/// read once (at the first view heap). Every held update is entered before
/// the pass returns.
pub(crate) fn census_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = census_rule(std::env::var("WINMAC_CENSUS_BATCH").ok().as_deref());
        let on = asked && census_fast();
        if on {
            tracing::info!(
                "WINMAC_CENSUS_BATCH=1: heap sync passes hold the census updates of mirror and make_null too, \
                 entered 256 at a time and before the pass returns"
            );
        } else if asked {
            tracing::warn!("WINMAC_CENSUS_BATCH=1 does nothing without WINMAC_CENSUS_FAST=1");
        }
        on
    })
}

/// Whether block-compressed host textures are made castable only to their
/// sRGB partner (`crate::resource::castable_metal`):
/// Metal views block-compressed memory only in its own compression and
/// aborts the process (SIGABRT `0x80000101`) on a view in another; Series
/// A title can reuse BC5 memory as BC7. Such memory then gets its
/// own host texture, as on hosts that refuse castable lists, and a copy that
/// asked for a same-family cast (BC5 UNORM as SNORM) no longer finds it in the
/// list. Only with `WINMAC_METAL_BC_CASTS=1` and under Wine (`wine`, asked
/// only then), read once (at the first colour host texture).
pub(crate) fn metal_bc_casts(wine: impl FnOnce() -> bool) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = bc_casts_rule(std::env::var("WINMAC_METAL_BC_CASTS").ok().as_deref());
        let on = asked && wine();
        if on {
            tracing::info!(
                "WINMAC_METAL_BC_CASTS=1: block-compressed host textures are castable only to their sRGB partner; \
                 memory viewed in another compression gets its own host texture"
            );
        } else if asked {
            tracing::warn!("WINMAC_METAL_BC_CASTS=1 does nothing outside Wine");
        }
        on
    })
}

/// Whether a list's buffer barriers take the UAV writes since the last one
/// into its widened history in place (`crate::host::widened_in_place`):
/// the old way copies the whole history and the new
/// writes into a list made for `crate::widened::sync` at every barrier that
/// has widened RGB32 views to refresh (about 90,000 writes and 2 MB in
/// hackgods' world frames, 50 to 90 ms a frame of growing and freeing heap
/// blocks), and makes the list of a barrier's expanded writes again each
/// time. In place, the buffers stay with the list, and keep their room from
/// one use to the next. The same writes reach `sync` in the same order.
/// Only with `WINMAC_WIDENED_IN_PLACE=1`, read once (at the first barrier).
///
/// This is side A of `WINMAC_AB` (`crate::ab`); a host list reads its
/// title list's side from its reset to its close ([`widened_in_place_at`]).
pub(crate) fn widened_in_place() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = in_place_rule(std::env::var("WINMAC_WIDENED_IN_PLACE").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_WIDENED_IN_PLACE=1: buffer barriers take new UAV writes into the widened history without copying it"
            );
        }
        on
    })
}

/// mac: [`widened_in_place`] on `WINMAC_AB` side `b` (`crate::ab`).
pub(crate) fn widened_in_place_at(b: bool) -> bool {
    crate::ab::flag_at("WINMAC_WIDENED_IN_PLACE", b, widened_in_place(), |v| in_place_rule(Some(v)))
}

/// Whether a write snapshot keeps only
/// the bytes each declared GPU write newly covers
/// (`crate::snapshot_spans::Spans`), instead of merging overlapping
/// declarations into one segment copied again whenever it grows. Only for
/// unmarked writes (marked ones keep no snapshot). Only with
/// `WINMAC_SNAPSHOT_SPANS=1`, read once.
///
/// mac: `WINMAC_AB=WINMAC_SNAPSHOT_SPANS` (`crate::ab`): a snapshot keeps
/// the form its first capture took until copy-back empties it
/// (`crate::shadow::Shadow::writing`), so a flip changes the next ones.
pub(crate) fn snapshot_spans() -> bool {
    #[cfg(test)]
    if tests::SPANS_HERE.with(std::cell::Cell::get) {
        return true;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    let a = *ON.get_or_init(|| {
        let on = spans_rule(std::env::var("WINMAC_SNAPSHOT_SPANS").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_SNAPSHOT_SPANS=1: write snapshots copy only the bytes no earlier declaration of the submission took"
            );
        }
        on
    });
    crate::ab::flag("WINMAC_SNAPSHOT_SPANS", a, |v| spans_rule(Some(v)))
}

/// `WINMAC_SNAPSHOT_SPANS`'s rule: on only for `1`.
fn spans_rule(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// Whether descriptor heap syncs (`crate::descriptor::sync_heaps`,
/// `crate::descriptor::host::sync_fast`) scan dirty pages in parallel with
/// verified-block fast skips, copy staged CPU descriptors via
/// `CopyDescriptorsSimple`, precompute `descriptor_as_data` words, skip
/// same-buffer retirements, and update the bindless census in place. Off
/// unless `WINMAC_HEAP_SYNC_FAST=1`.
///
/// mac: `WINMAC_AB=WINMAC_HEAP_SYNC_FAST` (`crate::ab`): read per heap-sync
/// pass; both sides leave `HostHeap` and `Viewed` in the same state.
pub(crate) fn heap_sync_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let a = *ON.get_or_init(|| {
        let on = heap_sync_fast_rule(std::env::var("WINMAC_HEAP_SYNC_FAST").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_HEAP_SYNC_FAST=1: heap syncs batch dirty pages, stage buffer views for CopyDescriptorsSimple, skip same-buffer retirements, and update census slots in place"
            );
        }
        on
    });
    crate::ab::flag("WINMAC_HEAP_SYNC_FAST", a, |v| heap_sync_fast_rule(Some(v)))
}

fn heap_sync_fast_rule(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// Whether marked and snapshot copy-backs scan 8 bytes at a time, batch
/// marked-page tracker and guard locks, and write back only coalesced changed
/// byte spans (`crate::copy_back_spans`, `crate::shadow::copy_back_fast`).
/// Worker splitting stays under `WINMAC_COPY_BACK_SPLIT`. Off unless
/// `WINMAC_COPY_BACK_SPANS=1`.
///
/// mac: `WINMAC_AB=WINMAC_COPY_BACK_SPANS` (`crate::ab`): read per copy-back
/// call, and both sides leave `Shadow` and page guards in the same state.
pub(crate) fn copy_back_spans() -> bool {
    #[cfg(test)]
    if tests::COPY_BACK_SPANS_HERE.with(std::cell::Cell::get) {
        return true;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    let a = *ON.get_or_init(|| {
        let on = copy_back_spans_rule(std::env::var("WINMAC_COPY_BACK_SPANS").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_COPY_BACK_SPANS=1: marked and snapshot copy-backs word-scan pages, batch marked-page guard locks, and write back only changed byte spans"
            );
        }
        on
    });
    crate::ab::flag("WINMAC_COPY_BACK_SPANS", a, |v| copy_back_spans_rule(Some(v)))
}

/// `WINMAC_COPY_BACK_SPANS`'s rule: on only for `1`.
fn copy_back_spans_rule(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// Whether a title copy made while a
/// submission is prepared (not into memory shown at two addresses) makes
/// only the pending refreshes whose queued ranges reach its window, leaving
/// the others queued until the submission's flush (`crate::host`,
/// `Batch::title_copied`). Off: every title copy makes all pending
/// refreshes first, as before. Only with `WINMAC_FLUSH_OVERLAPPING=1`, read
/// once.
///
/// mac: `WINMAC_AB=WINMAC_FLUSH_OVERLAPPING` (`crate::ab`): a submission's
/// batch takes the side once, when it is made.
pub(crate) fn flush_overlapping() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let a = *ON.get_or_init(|| {
        let on = overlapping_rule(std::env::var("WINMAC_FLUSH_OVERLAPPING").ok().as_deref());
        if on {
            tracing::info!(
                "WINMAC_FLUSH_OVERLAPPING=1: a title copy makes only the pending refreshes it can change"
            );
        }
        on
    });
    crate::ab::flag("WINMAC_FLUSH_OVERLAPPING", a, |v| overlapping_rule(Some(v)))
}

/// `WINMAC_FLUSH_OVERLAPPING`'s rule: on only for `1`.
fn overlapping_rule(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// `WINMAC_METAL_BC_CASTS`'s rule: on only for `1`.
fn bc_casts_rule(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// `WINMAC_WIDENED_IN_PLACE`'s rule: on only for `1`.
fn in_place_rule(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// What a heap sync does with a slot it finds rewritten with a view of a
/// placed texture (`WINMAC_PLACED_AT_ONCE`, notes/flicker.md). Without it
/// the slot is left null until a shader has read it: one submission of
/// zeros for the draws that pick it by index, an object black for a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlacedAtOnce {
    /// Unset, empty or `0`: as before.
    Off,
    /// `1`: the slot is made at once when the texture's host texture is
    /// made already (making the view then makes no texture).
    Made,
    /// `keep`: as `1`, and a slot that held a host view keeps it until a
    /// shader has read the slot (the old texture for that submission
    /// instead of zeros; the title moving a texture leaves the same texels).
    Keep,
    /// `all`: every such slot is made at once, its texture made if it is
    /// not yet (the host textures the null rule spares: memory).
    All,
    /// `read`: as `keep`, and a slot a shader read through the heap in the
    /// last `WINMAC_PLACED_READ_FRAMES` frames is made at once as with
    /// `all` (`crate::placed_read`).
    Read,
}

impl PlacedAtOnce {
    /// Whether a view whose host texture is made is made at once.
    pub(crate) fn made(self) -> bool {
        self != PlacedAtOnce::Off
    }

    /// Whether a slot left for later keeps the host view it held (`keep`,
    /// and `read` for the slots it does not make at once).
    pub(crate) fn keeps(self) -> bool {
        matches!(self, PlacedAtOnce::Keep | PlacedAtOnce::Read)
    }
}

/// `WINMAC_PLACED_AT_ONCE`'s rule.
fn placed_rule(value: Option<&str>) -> PlacedAtOnce {
    match value.map(str::trim) {
        Some("1") => PlacedAtOnce::Made,
        Some("keep") => PlacedAtOnce::Keep,
        Some("all") => PlacedAtOnce::All,
        Some("read") => PlacedAtOnce::Read,
        _ => PlacedAtOnce::Off,
    }
}

/// `WINMAC_PLACED_AT_ONCE`, read once ([`PlacedAtOnce`]).
///
/// mac: `WINMAC_AB=WINMAC_PLACED_AT_ONCE` (`crate::ab`): side B is off
/// where A is on, else `all`, or `=<value>`; read once a slot a heap sync
/// makes. A slot made either way stays valid the other way: a view made at
/// once stays until the slot is rewritten, a slot left null is made when a
/// shader reads it.
pub(crate) fn placed_at_once() -> PlacedAtOnce {
    #[cfg(test)]
    if let Some(mode) = tests::PLACED_HERE.with(std::cell::Cell::get) {
        return mode;
    }
    static ON: OnceLock<PlacedAtOnce> = OnceLock::new();
    let a = *ON.get_or_init(|| {
        let mode = placed_rule(std::env::var("WINMAC_PLACED_AT_ONCE").ok().as_deref());
        match mode {
            PlacedAtOnce::Off => {}
            PlacedAtOnce::Made => tracing::info!(
                "WINMAC_PLACED_AT_ONCE=1: heap slots rewritten with views of placed textures whose host texture is made are made at once, not left null until read"
            ),
            PlacedAtOnce::Keep => tracing::info!(
                "WINMAC_PLACED_AT_ONCE=keep: as =1, and a slot that showed a view keeps it until a shader reads the slot, not null"
            ),
            PlacedAtOnce::All => tracing::info!(
                "WINMAC_PLACED_AT_ONCE=all: every heap slot rewritten with a view of a placed texture is made at once, its texture made if need be"
            ),
            // Its line is `crate::placed_read`'s, with the window.
            PlacedAtOnce::Read => {}
        }
        mode
    });
    crate::ab::value(
        "WINMAC_PLACED_AT_ONCE",
        a,
        |a| if a.made() { PlacedAtOnce::Off } else { PlacedAtOnce::All },
        |v| placed_rule(Some(v)),
    )
}

/// Which views a record names whole instead of through the view table
/// (`crate::descriptor::inline`):
/// `WINMAC_VIEW_INLINE=1`, constant buffer views; `all`, also views of
/// placed memory. Unset or `0`: every view is a table entry, as before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewInline {
    Off,
    Constants,
    All,
}

/// `WINMAC_VIEW_INLINE`'s rule.
fn view_inline_rule(value: Option<&str>) -> ViewInline {
    match value.map(str::trim) {
        Some("1") => ViewInline::Constants,
        Some("all") => ViewInline::All,
        _ => ViewInline::Off,
    }
}

/// `WINMAC_VIEW_INLINE`, read once ([`ViewInline`]).
pub(crate) fn view_inline() -> ViewInline {
    static ON: OnceLock<ViewInline> = OnceLock::new();
    *ON.get_or_init(|| {
        let mode = view_inline_rule(std::env::var("WINMAC_VIEW_INLINE").ok().as_deref());
        match mode {
            ViewInline::Off => {}
            ViewInline::Constants => tracing::info!(
                "WINMAC_VIEW_INLINE=1: constant buffer views are named whole in their records, not entries of the view table"
            ),
            ViewInline::All => tracing::info!(
                "WINMAC_VIEW_INLINE=all: constant buffer views and views of placed memory are named whole in their records, not entries of the view table"
            ),
        }
        mode
    })
}

#[cfg(test)]
mod view_inline_tests {
    use super::{ViewInline, view_inline_rule};

    #[test]
    fn views_are_entries_unless_the_switch_says_otherwise() {
        assert_eq!(view_inline_rule(None), ViewInline::Off);
        assert_eq!(view_inline_rule(Some("0")), ViewInline::Off);
        assert_eq!(view_inline_rule(Some("yes")), ViewInline::Off);
        assert_eq!(view_inline_rule(Some("1")), ViewInline::Constants);
        assert_eq!(view_inline_rule(Some(" all ")), ViewInline::All);
    }
}

#[cfg(test)]
mod census_tests {
    use super::{bc_casts_rule, census_rule, in_place_rule};

    #[test]
    fn metal_bc_casts_are_off_unless_it_is_1() {
        for off in [None, Some(""), Some("0"), Some("yes"), Some("2")] {
            assert!(!bc_casts_rule(off), "{off:?}");
        }
        assert!(bc_casts_rule(Some("1")) && bc_casts_rule(Some(" 1 ")));
    }

    #[test]
    fn widened_in_place_is_off_unless_it_is_1() {
        for off in [None, Some(""), Some("0"), Some("yes"), Some("2")] {
            assert!(!in_place_rule(off), "{off:?}");
        }
        assert!(in_place_rule(Some("1")) && in_place_rule(Some(" 1 ")));
    }

    #[test]
    fn the_census_switch_is_off_unless_it_is_1() {
        for off in [None, Some(""), Some("0"), Some("yes"), Some("true"), Some("2")] {
            assert!(!census_rule(off), "{off:?}");
        }
        assert!(census_rule(Some("1")));
        assert!(census_rule(Some(" 1 ")));
    }

    #[test]
    fn placed_views_at_once_are_off_by_default() {
        use super::{PlacedAtOnce, placed_rule};
        for off in [None, Some(""), Some("0"), Some("yes"), Some("true"), Some("2"), Some("Keep")] {
            assert_eq!(placed_rule(off), PlacedAtOnce::Off, "{off:?}");
            assert!(!placed_rule(off).made());
        }
        assert_eq!(placed_rule(Some(" 1 ")), PlacedAtOnce::Made);
        assert_eq!(placed_rule(Some("keep")), PlacedAtOnce::Keep);
        assert_eq!(placed_rule(Some("all")), PlacedAtOnce::All);
        assert_eq!(placed_rule(Some(" read ")), PlacedAtOnce::Read);
        assert!(
            [PlacedAtOnce::Made, PlacedAtOnce::Keep, PlacedAtOnce::All, PlacedAtOnce::Read].iter().all(|m| m.made())
        );
        // `read` keeps a slot's old view where it does not make it at once.
        assert_eq!(
            [PlacedAtOnce::Off, PlacedAtOnce::Made, PlacedAtOnce::Keep, PlacedAtOnce::All, PlacedAtOnce::Read]
                .map(PlacedAtOnce::keeps),
            [false, false, true, false, true]
        );
        // Read once; the tests never set it.
        if std::env::var_os("WINMAC_PLACED_AT_ONCE").is_none() {
            assert_eq!(super::placed_at_once(), PlacedAtOnce::Off);
        }
    }

    #[test]
    fn the_census_batch_is_off_by_default() {
        // Read once; the tests never set it.
        if std::env::var_os("WINMAC_CENSUS_BATCH").is_none() {
            assert!(!super::census_batch());
        }
    }
}

#[cfg(test)]
mod clamp_tests {
    use super::{clamps, dispatch_rule};

    #[test]
    fn the_clamp_switch_is_off_unless_it_is_1_or_hoist() {
        for off in [None, Some(""), Some("0"), Some("yes"), Some("batch"), Some("2")] {
            assert_eq!(clamps(off), [false, false], "{off:?}");
        }
        assert_eq!(clamps(Some("1")), [true, true]);
        assert_eq!(clamps(Some(" 1 ")), [true, true]);
        assert_eq!(clamps(Some("hoist")), [true, false]);
    }

    #[test]
    fn the_dispatch_clamp_switch_is_off_unless_it_is_1() {
        for off in [None, Some(""), Some("0"), Some("yes"), Some("hoist"), Some("2")] {
            assert!(!dispatch_rule(off), "{off:?}");
        }
        assert!(dispatch_rule(Some("1")));
        assert!(dispatch_rule(Some(" 1 ")));
    }
}

/// mac: `WINMAC_AB` (`crate::ab`): side B of each switch read here. The
/// tests set none of these switches, so side A is each one's default.
#[cfg(test)]
mod ab_tests {
    use super::*;

    /// Runs `f` with `WINMAC_AB=<toggle>` on side `b` on this thread.
    fn with(toggle: &str, b: bool, f: impl FnOnce()) {
        crate::ab::force(Some(crate::ab::parse(toggle).unwrap()), b);
        f();
        crate::ab::force(None, false);
    }

    fn unset(names: &[&str]) -> bool {
        names.iter().all(|n| std::env::var_os(n).is_none())
    }

    #[test]
    fn on_off_switches_read_the_opposite_or_the_value_on_side_b() {
        if !unset(&["WINMAC_FLUSH_OVERLAPPING", "WINMAC_SNAPSHOT_SPANS", "WINMAC_HEAP_SYNC_FAST", "WINMAC_COPY_BACK_SPANS", "WINMAC_SYNC_EPOCH", "WINMAC_WIDENED_IN_PLACE"]) {
            return;
        }
        assert!(!flush_overlapping() && !snapshot_spans() && !heap_sync_fast() && !copy_back_spans() && !sync_epoch(|| false) && !widened_in_place());
        with("WINMAC_FLUSH_OVERLAPPING:10", true, || assert!(flush_overlapping()));
        with("WINMAC_FLUSH_OVERLAPPING:10", false, || assert!(!flush_overlapping(), "side A: as set"));
        with("WINMAC_FLUSH_OVERLAPPING=0:10", true, || assert!(!flush_overlapping(), "=0 on side B: off (A/A)"));
        with("WINMAC_SNAPSHOT_SPANS:10", true, || {
            assert!(snapshot_spans());
            assert!(!flush_overlapping(), "another switch keeps side A");
        });
        with("WINMAC_HEAP_SYNC_FAST:10", true, || {
            assert!(heap_sync_fast());
            assert!(!snapshot_spans(), "another switch keeps side A");
        });
        with("WINMAC_COPY_BACK_SPANS:10", true, || {
            assert!(copy_back_spans());
            assert!(!snapshot_spans(), "another switch keeps side A");
        });
        with("WINMAC_SYNC_EPOCH:10", true, || assert!(sync_epoch(|| false)));
        // A list's side, not the side now.
        with("WINMAC_WIDENED_IN_PLACE:10", false, || {
            assert!(widened_in_place_at(true) && !widened_in_place_at(false));
        });
    }

    #[test]
    fn quick_sync_flips_only_its_views() {
        if !unset(&["WINMAC_QUICK_SYNC"]) {
            return;
        }
        let a = quick_sync(|| true);
        with("WINMAC_QUICK_SYNC:10", true, || assert_eq!(quick_sync(|| true), [a[0], !a[1]]));
        with("WINMAC_QUICK_SYNC=views:10", true, || assert_eq!(quick_sync(|| true), [a[0], true]));
        with("WINMAC_QUICK_SYNC=0:10", true, || assert_eq!(quick_sync(|| true), [a[0], false]));
    }

    #[test]
    fn placed_views_are_made_at_once_on_side_b_where_side_a_leaves_them() {
        if !unset(&["WINMAC_PLACED_AT_ONCE"]) {
            return;
        }
        assert_eq!(placed_at_once(), PlacedAtOnce::Off);
        with("WINMAC_PLACED_AT_ONCE:10", true, || assert_eq!(placed_at_once(), PlacedAtOnce::All));
        with("WINMAC_PLACED_AT_ONCE=keep:10", true, || assert_eq!(placed_at_once(), PlacedAtOnce::Keep));
        with("WINMAC_PLACED_AT_ONCE=read:10", true, || assert_eq!(placed_at_once(), PlacedAtOnce::Read));
    }

    #[test]
    fn clamps_flip_per_list_and_take_the_dispatch_clamps_along() {
        if !unset(&["WINMAC_BATCH_CLAMPS", "WINMAC_DISPATCH_CLAMPS"]) {
            return;
        }
        assert_eq!(batch_clamps_at(false), [false, false]);
        with("WINMAC_BATCH_CLAMPS:10", false, || {
            assert_eq!(batch_clamps_at(true), [true, true], "a list on side B");
            assert_eq!(batch_clamps_at(false), [false, false], "a list on side A");
            assert!(!dispatch_clamps_at(true), "dispatch clamps not asked for: off on both sides");
        });
        with("WINMAC_BATCH_CLAMPS=hoist:10", false, || assert_eq!(batch_clamps_at(true), [true, false]));
        // Dispatch clamps asked for on side B only hoist where side B hoists.
        with("WINMAC_DISPATCH_CLAMPS:10", false, || {
            assert!(!dispatch_clamps_at(true), "side A does not hoist the draws' clamps");
        });
    }

    #[test]
    fn the_copy_order_split_flips_per_list() {
        if !unset(&["WINMAC_COPY_ORDER"]) || tests::FORCED_COPY_ORDER.load(std::sync::atomic::Ordering::Relaxed) > 0 {
            return;
        }
        assert_eq!(copy_order_split_at(false), None);
        with("WINMAC_COPY_ORDER:10", false, || {
            // (Another test may force the split on meanwhile: then both are.)
            if tests::FORCED_COPY_ORDER.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                assert_eq!(copy_order_split_at(true), Some(usize::MAX));
                assert_eq!(copy_order_split_at(false), None);
            }
        });
        with("WINMAC_COPY_ORDER=split:4096:10", false, || {
            if tests::FORCED_COPY_ORDER.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                assert_eq!(copy_order_split_at(true), Some(4096));
            }
        });
    }
}

/// [`lock_writers`]' rule: helper lanes, low keys.
fn writers(value: Option<&str>, default: bool) -> [bool; 2] {
    match value {
        Some("helpers") => [true, false],
        value => [setting(value, default); 2],
    }
}

/// `WINMAC_ASYNC_HEAP_SYNC`'s rule (`crate::descriptor::ahead`): off when
/// unset, empty or `0`; else on, and the milliseconds between a round of
/// the heap sync and the next while the GPU still runs: 8 for `1` (or
/// anything that is no number), a larger number for itself.
pub(crate) fn heap_sync_pause(value: Option<&str>) -> Option<u64> {
    match value {
        None | Some("" | "0") => None,
        Some(v) => Some(v.parse::<u64>().ok().filter(|&ms| ms > 1).unwrap_or(8)),
    }
}

/// `WINMAC_HEAP_LOCKS`'s rule (`crate::descriptor::slots`): whether a host
/// heap's slots get locks of their own, and whether lock waits and made
/// slots are counted. Unset, empty or `0`: neither, as before; `count`:
/// the one lock as before, counted; anything else: both.
pub(crate) fn heap_locks(value: Option<&str>) -> [bool; 2] {
    match value {
        None | Some("" | "0") => [false, false],
        Some("count") => [false, true],
        Some(_) => [true, true],
    }
}

/// `WINMAC_HEAP_SYNC_THREADS`'s rule (`crate::descriptor::pool`): the
/// threads a heap sync makes a pass's changed slots on, its own among them;
/// 1 is the syncing thread alone, as before. Unset, no number, 0 or 1: 1;
/// a larger number: itself, `most` at most. Always 1 unless the heap's
/// slots have locks of their own (`split`, `WINMAC_HEAP_LOCKS=1`).
pub(crate) fn heap_sync_threads(value: Option<&str>, split: bool, most: usize) -> usize {
    let asked = value.and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1);
    if split { asked.clamp(1, most.max(1)) } else { 1 }
}

/// mac: what `WINMAC_ALIAS_PHYSICAL` asks of the title's physical pages
/// (stage 2, `crate::alias::physical_heap`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AliasPhysical {
    /// Unset, empty or `0`: nothing, not even the counts (`crate::physical_runs`);
    /// each section is a pagefile section, as before.
    Off,
    /// `count`, or a value that names nothing built: stage 2's counts alone.
    Count,
    /// `cpu`: each section is backed by a CPU-visible D3D12 heap and every
    /// title view of its pages is remapped onto it (a
    /// section heap): the heap backing alone, with the counts; the GPU still
    /// reads the pages through host copies.
    Cpu,
    /// `gpu`: `cpu`, and one reserved buffer per piece of each placeholder
    /// reservation, tiled from the heaps as the title maps its pages
    /// (`crate::alias_physical`). A range that is one unbroken run of one
    /// section's pages is a view of a placed buffer over that section's heap
    /// (canonical: every title address of a page reaches one GPU range);
    /// other ranges in one piece are views of the piece.
    Gpu,
    /// `gpu-tiles`: `gpu` without the section views: every range in one piece
    /// is a view of the piece (I4's order, for comparison).
    GpuTiles,
    /// `gpu-single`: `gpu-tiles`, but a range with a page shown at two or
    /// more addresses keeps its copy (`notes/alias-physical-design.md` §3).
    GpuSingle,
    /// `verify`: `gpu`'s heaps, pieces, tile flushes and views, but nothing
    /// is drawn through the views: every lookup keeps its host copy, as with
    /// the switch off, and each view `gpu` would have bound is checked on the
    /// CPU against the title's bytes (`crate::alias_verify`,
    /// `notes/alias-physical-debug.md`).
    Verify,
    /// `verify-tiles`: `verify` in `gpu-tiles`' order (no section views).
    VerifyTiles,
    /// `gpu-sections`: `gpu`'s views of sections alone: no reserved pieces,
    /// no tile mappings, no sink and no flush. A range that is one run of one
    /// section's pages is a view of the placed buffer over the section's heap
    /// (every title address of a page reaches that one GPU range); every other
    /// range keeps its host copy, as with the switch off
    ///.
    GpuSections,
    /// `verify-sections`: `verify` for `gpu-sections` (views of sections only,
    /// checked, never drawn through).
    VerifySections,
    /// `gpu-ranges-old`: `gpu` with I4b's rule for views beside copies (a
    /// lookup over tiles views of the other kind hold keeps a copy, and
    /// nothing else), for comparison with the one-range rule.
    GpuRangesOld,
    /// `verify-ranges-old`: `verify` with I4b's rule, as `gpu-ranges-old`.
    VerifyRangesOld,
}

impl AliasPhysical {
    /// Whether the title's sections get heaps.
    pub(crate) fn heaps(self) -> bool {
        matches!(
            self,
            AliasPhysical::Cpu
                | AliasPhysical::Gpu
                | AliasPhysical::GpuTiles
                | AliasPhysical::GpuSingle
                | AliasPhysical::Verify
                | AliasPhysical::VerifyTiles
                | AliasPhysical::GpuSections
                | AliasPhysical::VerifySections
                | AliasPhysical::GpuRangesOld
                | AliasPhysical::VerifyRangesOld
        )
    }

    /// Whether the GPU side is on (`crate::alias_physical`): the GPU reads the
    /// pages through views of the sections' heaps and (but `gpu-sections`)
    /// of the reservations' pieces, or (`verify`) their views are checked
    /// and not used.
    pub(crate) fn gpu(self) -> bool {
        matches!(
            self,
            AliasPhysical::Gpu
                | AliasPhysical::GpuTiles
                | AliasPhysical::GpuSingle
                | AliasPhysical::Verify
                | AliasPhysical::VerifyTiles
                | AliasPhysical::GpuSections
                | AliasPhysical::VerifySections
                | AliasPhysical::GpuRangesOld
                | AliasPhysical::VerifyRangesOld
        )
    }

    /// Whether the reservations get pieces, reserved buffers tiled from the
    /// heaps as the title maps its pages (all GPU modes but `gpu-sections`
    /// and `verify-sections`, which never map a tile).
    pub(crate) fn pieces(self) -> bool {
        self.gpu() && !matches!(self, AliasPhysical::GpuSections | AliasPhysical::VerifySections)
    }

    /// Whether runs of a section's pages are views of the section's heap
    /// (`=gpu`, canonical views first; `=verify` checks them).
    pub(crate) fn canonical(self) -> bool {
        matches!(
            self,
            AliasPhysical::Gpu
                | AliasPhysical::Verify
                | AliasPhysical::GpuSections
                | AliasPhysical::VerifySections
                | AliasPhysical::GpuRangesOld
                | AliasPhysical::VerifyRangesOld
        )
    }

    /// Whether a heap tile is reached through one GPU range at most while
    /// views reach it (`crate::one_range`): all canonical modes but
    /// `gpu-ranges-old` and `verify-ranges-old`, which keep I4b's rule.
    pub(crate) fn one_range(self) -> bool {
        self.canonical() && !matches!(self, AliasPhysical::GpuRangesOld | AliasPhysical::VerifyRangesOld)
    }

    /// Whether the views are only checked, never drawn through (`verify`,
    /// `verify-tiles`, `verify-sections`, `verify-ranges-old`).
    pub(crate) fn verify(self) -> bool {
        matches!(
            self,
            AliasPhysical::Verify
                | AliasPhysical::VerifyTiles
                | AliasPhysical::VerifySections
                | AliasPhysical::VerifyRangesOld
        )
    }

    /// The switch as written.
    pub(crate) fn name(self) -> &'static str {
        match self {
            AliasPhysical::Off => "WINMAC_ALIAS_PHYSICAL unset",
            AliasPhysical::Count => "WINMAC_ALIAS_PHYSICAL=count",
            AliasPhysical::Cpu => "WINMAC_ALIAS_PHYSICAL=cpu",
            AliasPhysical::Gpu => "WINMAC_ALIAS_PHYSICAL=gpu",
            AliasPhysical::GpuTiles => "WINMAC_ALIAS_PHYSICAL=gpu-tiles",
            AliasPhysical::GpuSingle => "WINMAC_ALIAS_PHYSICAL=gpu-single",
            AliasPhysical::Verify => "WINMAC_ALIAS_PHYSICAL=verify",
            AliasPhysical::VerifyTiles => "WINMAC_ALIAS_PHYSICAL=verify-tiles",
            AliasPhysical::GpuSections => "WINMAC_ALIAS_PHYSICAL=gpu-sections",
            AliasPhysical::VerifySections => "WINMAC_ALIAS_PHYSICAL=verify-sections",
            AliasPhysical::GpuRangesOld => "WINMAC_ALIAS_PHYSICAL=gpu-ranges-old",
            AliasPhysical::VerifyRangesOld => "WINMAC_ALIAS_PHYSICAL=verify-ranges-old",
        }
    }
}

/// mac: `WINMAC_WITHHELD_COPIES` (`notes/alias-physical-debug.md`, "Withheld
/// writes"): which ranges written by programs using title memory stop being
/// written through an alias (`WINMAC_ALIAS_BUFFERS`) or a view
/// (`WINMAC_ALIAS_PHYSICAL=gpu`) and get a host copy instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WithheldCopies {
    /// Unset, empty or `0`: none, as before (withheld writes through an
    /// alias or a view are in title memory and stay).
    Off,
    /// `1`: a range in which a withheld write landed in title memory, from
    /// then on (carved at the submission's finish).
    Evidence,
    /// `all`: every range such a program binds for unordered access through
    /// a root view, before it is bound, whether its writes are withheld or
    /// not (for comparison).
    All,
}

/// [`WithheldCopies`], read once.
pub(crate) fn withheld_copies() -> WithheldCopies {
    static RULE: OnceLock<WithheldCopies> = OnceLock::new();
    *RULE.get_or_init(|| {
        let value = std::env::var("WINMAC_WITHHELD_COPIES").ok();
        let rule = withheld_copies_rule(value.as_deref());
        if rule != WithheldCopies::Off {
            tracing::info!(
                "WINMAC_WITHHELD_COPIES={}: {} gets a host copy, never an alias or a view, so that what \
                 programs using title memory write while it is withheld stays out of title memory; frame line \
                 'withheld writes'",
                value.as_deref().unwrap_or_default().trim(),
                if rule == WithheldCopies::All {
                    "every range such a program binds for unordered access through a root view"
                } else {
                    "a range in which a withheld write landed in title memory, from then on,"
                }
            );
        }
        rule
    })
}

fn withheld_copies_rule(value: Option<&str>) -> WithheldCopies {
    match value.map(str::trim) {
        Some("1") => WithheldCopies::Evidence,
        Some("all") => WithheldCopies::All,
        _ => WithheldCopies::Off,
    }
}

/// [`AliasPhysical`], read once (at the title's first `xmem` call that asks).
/// Any other value gives the counts alone, with a warning.
pub(crate) fn alias_physical() -> AliasPhysical {
    static RULE: OnceLock<AliasPhysical> = OnceLock::new();
    *RULE.get_or_init(|| {
        let value = std::env::var("WINMAC_ALIAS_PHYSICAL").ok();
        let (rule, known) = alias_physical_rule(value.as_deref());
        if !known {
            tracing::warn!(
                "WINMAC_ALIAS_PHYSICAL={}: not one of count, cpu, gpu, gpu-tiles, gpu-single, gpu-sections, gpu-ranges-old, \
                 verify, verify-tiles, verify-sections and verify-ranges-old; stage 2's counts alone",
                value.as_deref().unwrap_or_default()
            );
        }
        if rule != AliasPhysical::Off {
            tracing::info!(
                "WINMAC_ALIAS_PHYSICAL: stage 2's counts of the title's physical pages, in the physical pages line"
            );
        }
        rule
    })
}

/// [`alias_physical`]'s rule, and whether the value names something built.
fn alias_physical_rule(value: Option<&str>) -> (AliasPhysical, bool) {
    match value.map(str::trim) {
        None | Some("" | "0") => (AliasPhysical::Off, true),
        Some("count") => (AliasPhysical::Count, true),
        Some("cpu") => (AliasPhysical::Cpu, true),
        Some("gpu") => (AliasPhysical::Gpu, true),
        Some("gpu-tiles") => (AliasPhysical::GpuTiles, true),
        Some("gpu-single") => (AliasPhysical::GpuSingle, true),
        Some("verify") => (AliasPhysical::Verify, true),
        Some("verify-tiles") => (AliasPhysical::VerifyTiles, true),
        Some("gpu-sections") => (AliasPhysical::GpuSections, true),
        Some("verify-sections") => (AliasPhysical::VerifySections, true),
        Some("gpu-ranges-old") => (AliasPhysical::GpuRangesOld, true),
        Some("verify-ranges-old") => (AliasPhysical::VerifyRangesOld, true),
        Some(_) => (AliasPhysical::Count, false),
    }
}

/// A switch's state: `0` off, `1` on, anything else (and unset) `default`.
fn setting(value: Option<&str>, default: bool) -> bool {
    match value {
        Some("0") => false,
        Some("1") => true,
        _ => default,
    }
}

/// mac: why `WINMAC_AB` (`crate::ab`) cannot flip switch `name` in this
/// run (side B's `value`, if given), asked at the first present: a side
/// the switch's own rules refuse would measure nothing, or a picture the
/// line never runs with.
#[cfg(windows)]
pub(crate) fn ab_blocked(name: &str, value: Option<&str>) -> Option<String> {
    let _ = value;
    match name {
        "WINMAC_SYNC_EPOCH" if crate::host::unwaited::flights::on() => {
            Some("WINMAC_SYNC_EPOCH does nothing with WINMAC_FLIGHTS=1".to_owned())
        }
        "WINMAC_DISPATCH_CLAMPS" if !batch_clamps()[0] => {
            Some("WINMAC_DISPATCH_CLAMPS does nothing without WINMAC_BATCH_CLAMPS=1 or hoist".to_owned())
        }
        // `crate::alias` turns the aliasing on only with the split: off on
        // side B, commands before a title copy into aliased memory would
        // read its new bytes.
        "WINMAC_COPY_ORDER" if crate::alias::enabled() && copy_order_split_at(true).is_none() => Some(
            "WINMAC_ALIAS_BUFFERS is on, which needs WINMAC_COPY_ORDER=split on both sides \
             (side B may be =split:<bytes>)"
                .to_owned(),
        ),
        _ => None,
    }
}

/// The cache key `build` for translations made with these settings. A
/// setting that is off adds nothing, so the entries made without it stay
/// the ones read.
pub(crate) fn key(
    build: &[u8; 32],
    early_depth: bool,
    lock_writers: [bool; 2],
    lds_order: bool,
    exchange: bool,
    uav_size_level0: bool,
    walk: bool,
) -> [u8; 32] {
    if !early_depth
        && lock_writers == [false; 2]
        && !lds_order
        && !exchange
        && !uav_size_level0
        && !walk
    {
        return *build;
    }
    let mut h = blake3::Hasher::new();
    h.update(build);
    if early_depth {
        h.update(b"early depth");
    }
    if lock_writers[0] {
        h.update(b"atomic lock helpers");
    }
    if lock_writers[1] {
        h.update(b"atomic lock keys");
    }
    if lds_order {
        h.update(b"lds order");
    }
    if exchange {
        h.update(b"halves exchange");
    }
    if uav_size_level0 {
        h.update(b"uav size level 0");
    }
    if walk {
        h.update(b"halves walk");
    }
    *h.finalize().as_bytes()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{
        AliasPhysical, WithheldCopies, alias_physical_rule, withheld_copies_rule, copy_order, epoch, heap_locks, copy_back_spans_rule, heap_sync_fast_rule, heap_sync_pause,
        heap_sync_threads, key, overlapping_rule, quick, setting, spans_rule, texture_workers,
        uav_size, whole_wave_lds, writers,
    };

    #[test]
    fn alias_physical_counts_only_when_set() {
        assert!(AliasPhysical::Gpu.heaps() && AliasPhysical::Gpu.gpu());
        assert!(AliasPhysical::Gpu.canonical() && !AliasPhysical::Gpu.verify());
        for tiles in [AliasPhysical::GpuTiles, AliasPhysical::GpuSingle] {
            assert!(tiles.heaps() && tiles.gpu() && !tiles.canonical() && !tiles.verify(), "{tiles:?}");
        }
        // Verify modes run the GPU side's bookkeeping and only check its views.
        let v = AliasPhysical::Verify;
        assert!(v.heaps() && v.gpu() && v.canonical() && v.verify());
        let v = AliasPhysical::VerifyTiles;
        assert!(v.heaps() && v.gpu() && !v.canonical() && v.verify());
        assert!(!AliasPhysical::Cpu.verify() && !AliasPhysical::Count.verify());
        // Sections alone: no pieces, no tiles.
        for s in [AliasPhysical::GpuSections, AliasPhysical::VerifySections] {
            assert!(s.heaps() && s.gpu() && s.canonical() && !s.pieces(), "{s:?}");
        }
        assert!(AliasPhysical::VerifySections.verify() && !AliasPhysical::GpuSections.verify());
        for pieces in [
            AliasPhysical::Gpu,
            AliasPhysical::Verify,
            AliasPhysical::GpuTiles,
            AliasPhysical::GpuSingle,
            AliasPhysical::VerifyTiles,
        ] {
            assert!(pieces.pieces(), "{pieces:?}");
        }
        assert!(!AliasPhysical::Cpu.pieces() && !AliasPhysical::Off.pieces());
        // The one-range rule: every canonical mode but the old ones.
        for one in [
            AliasPhysical::Gpu,
            AliasPhysical::Verify,
            AliasPhysical::GpuSections,
            AliasPhysical::VerifySections,
        ] {
            assert!(one.one_range(), "{one:?}");
        }
        for old in [AliasPhysical::GpuRangesOld, AliasPhysical::VerifyRangesOld] {
            assert!(old.gpu() && old.canonical() && old.pieces() && !old.one_range(), "{old:?}");
        }
        assert!(AliasPhysical::VerifyRangesOld.verify() && !AliasPhysical::GpuRangesOld.verify());
        for tiles in [AliasPhysical::GpuTiles, AliasPhysical::GpuSingle, AliasPhysical::VerifyTiles] {
            assert!(!tiles.one_range(), "{tiles:?}");
        }
        assert!(AliasPhysical::Cpu.heaps() && !AliasPhysical::Cpu.gpu());
        assert!(!AliasPhysical::Count.heaps() && !AliasPhysical::Off.heaps());
        for off in [None, Some(""), Some("0")] {
            assert_eq!(
                alias_physical_rule(off),
                (AliasPhysical::Off, true),
                "{off:?}"
            );
        }
        for (value, rule) in [
            ("count", AliasPhysical::Count),
            (" count ", AliasPhysical::Count),
            ("cpu", AliasPhysical::Cpu),
            (" cpu ", AliasPhysical::Cpu),
            ("gpu", AliasPhysical::Gpu),
            ("gpu-tiles", AliasPhysical::GpuTiles),
            ("gpu-single", AliasPhysical::GpuSingle),
            ("verify", AliasPhysical::Verify),
            (" verify-tiles", AliasPhysical::VerifyTiles),
            ("gpu-sections", AliasPhysical::GpuSections),
            ("verify-sections ", AliasPhysical::VerifySections),
            ("gpu-ranges-old", AliasPhysical::GpuRangesOld),
            ("verify-ranges-old", AliasPhysical::VerifyRangesOld),
        ] {
            assert_eq!(alias_physical_rule(Some(value)), (rule, true), "{value:?}");
        }
        // Any other value: the counts, with a warning.
        for other in [Some("1"), Some("GPU"), Some("CPU"), Some("yes")] {
            assert_eq!(
                alias_physical_rule(other),
                (AliasPhysical::Count, false),
                "{other:?}"
            );
        }
    }

    #[test]
    fn withheld_copies_by_evidence_or_for_all() {
        for off in [None, Some(""), Some("0"), Some("yes"), Some("ALL")] {
            assert_eq!(withheld_copies_rule(off), WithheldCopies::Off, "{off:?}");
        }
        assert_eq!(withheld_copies_rule(Some("1")), WithheldCopies::Evidence);
        assert_eq!(withheld_copies_rule(Some(" 1 ")), WithheldCopies::Evidence);
        assert_eq!(withheld_copies_rule(Some("all")), WithheldCopies::All);
    }

    thread_local! {
        /// `snapshot_spans` is on for this thread's snapshots ([`SpansHere`]).
        pub(crate) static SPANS_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// While it lives, `snapshot_spans` is on for snapshots this thread
    /// starts, as with `WINMAC_SNAPSHOT_SPANS=1` (other threads' tests keep
    /// the default form).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) struct SpansHere;

    impl SpansHere {
        #[cfg_attr(not(windows), allow(dead_code))]
        pub(crate) fn new() -> Self {
            SPANS_HERE.with(|on| on.set(true));
            SpansHere
        }
    }

    impl Drop for SpansHere {
        fn drop(&mut self) {
            SPANS_HERE.with(|on| on.set(false));
        }
    }

    #[test]
    fn heap_sync_fast_is_on_only_when_asked_for() {
        assert!(heap_sync_fast_rule(Some("1")));
        assert!(heap_sync_fast_rule(Some(" 1 ")));
        for off in [None, Some(""), Some("0"), Some("2"), Some("on")] {
            assert!(!heap_sync_fast_rule(off), "{off:?}");
        }
    }

    thread_local! {
        /// `copy_back_spans` is on for this thread's copy-backs ([`CopyBackSpansHere`]).
        pub(crate) static COPY_BACK_SPANS_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) struct CopyBackSpansHere;

    impl CopyBackSpansHere {
        #[cfg_attr(not(windows), allow(dead_code))]
        pub(crate) fn new() -> Self {
            COPY_BACK_SPANS_HERE.with(|on| on.set(true));
            CopyBackSpansHere
        }
    }

    impl Drop for CopyBackSpansHere {
        fn drop(&mut self) {
            COPY_BACK_SPANS_HERE.with(|on| on.set(false));
        }
    }

    #[test]
    fn copy_back_spans_are_on_only_when_asked_for() {
        assert!(copy_back_spans_rule(Some("1")));
        assert!(copy_back_spans_rule(Some(" 1 ")));
        for off in [None, Some(""), Some("0"), Some("2"), Some("on")] {
            assert!(!copy_back_spans_rule(off), "{off:?}");
        }
    }

    thread_local! {
        /// `placed_at_once` on this thread, whatever the environment says
        /// ([`PlacedHere`]).
        pub(crate) static PLACED_HERE: std::cell::Cell<Option<super::PlacedAtOnce>> =
            const { std::cell::Cell::new(None) };
    }

    /// While it lives, `placed_at_once` is `mode` on this thread: for tests
    /// that assert what a heap sync does with a placed view under one rule,
    /// so that `WINMAC_PLACED_AT_ONCE` set for the suite (or `=read`'s
    /// history, one per process, filled by other tests) does not change it.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) struct PlacedHere(Option<super::PlacedAtOnce>);

    impl PlacedHere {
        #[cfg_attr(not(windows), allow(dead_code))]
        pub(crate) fn new(mode: super::PlacedAtOnce) -> Self {
            PlacedHere(PLACED_HERE.with(|here| here.replace(Some(mode))))
        }
    }

    impl Drop for PlacedHere {
        fn drop(&mut self) {
            PLACED_HERE.with(|here| here.set(self.0));
        }
    }

    #[test]
    fn a_placed_rule_pinned_here_holds_on_this_thread_only() {
        use super::{PlacedAtOnce, placed_at_once};
        let outside = placed_at_once();
        {
            let _read = PlacedHere::new(PlacedAtOnce::Read);
            assert_eq!(placed_at_once(), PlacedAtOnce::Read);
            {
                let _off = PlacedHere::new(PlacedAtOnce::Off);
                assert_eq!(placed_at_once(), PlacedAtOnce::Off);
            }
            assert_eq!(placed_at_once(), PlacedAtOnce::Read, "the outer pin is back");
            assert_eq!(std::thread::spawn(placed_at_once).join().unwrap(), outside, "other threads keep theirs");
        }
        assert_eq!(placed_at_once(), outside);
    }

    #[test]
    fn flushing_only_overlapping_refreshes_is_on_only_when_asked_for() {
        assert!(overlapping_rule(Some("1")));
        for off in [None, Some(""), Some("0"), Some("2"), Some("yes")] {
            assert!(!overlapping_rule(off), "{off:?}");
        }
    }

    #[test]
    fn snapshot_spans_are_on_only_when_asked_for() {
        assert!(spans_rule(Some("1")));
        assert!(spans_rule(Some(" 1 ")));
        for off in [None, Some(""), Some("0"), Some("2"), Some("on")] {
            assert!(!spans_rule(off), "{off:?}");
        }
    }

    #[test]
    fn texture_workers_are_a_quarter_of_the_cpus_unless_asked_for() {
        for off in [None, Some(""), Some("0"), Some("1"), Some("many")] {
            assert_eq!(texture_workers(off, 18), Some(4), "{off:?}");
            assert_eq!(texture_workers(off, 14), Some(3), "{off:?}");
            assert_eq!(texture_workers(off, 8), Some(2), "{off:?}");
            assert_eq!(texture_workers(off, 4), None, "{off:?}");
            assert_eq!(texture_workers(off, 1), None, "{off:?}");
        }
        assert_eq!(texture_workers(Some("6"), 18), Some(6));
        assert_eq!(texture_workers(Some(" 6 "), 14), Some(6));
        assert_eq!(texture_workers(Some("64"), 14), Some(14));
        assert_eq!(texture_workers(Some("2"), 18), Some(2));
        // Two asked for on a one-CPU machine: none, as before.
        assert_eq!(texture_workers(Some("2"), 1), None);
    }

    #[test]
    fn the_epoch_skip_is_on_only_when_asked_for() {
        assert!(epoch(Some("1")));
        // Unset, `0`, or a word: every request refreshes, as the bench needs.
        for off in [None, Some(""), Some("0"), Some("2"), Some("on"), Some("yes")] {
            assert!(!epoch(off), "{off:?}");
        }
    }

    /// How many tests have the copy-order split forced on right now.
    pub(crate) static FORCED_COPY_ORDER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// While it lives, `copy_order_split` is on for the process, as with
    /// `WINMAC_COPY_ORDER=split` (other tests then only note what their
    /// lists read).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) struct ForcedCopyOrder;

    #[cfg_attr(not(windows), allow(dead_code))]
    impl ForcedCopyOrder {
        pub(crate) fn on() -> ForcedCopyOrder {
            FORCED_COPY_ORDER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            ForcedCopyOrder
        }
    }

    impl Drop for ForcedCopyOrder {
        fn drop(&mut self) {
            FORCED_COPY_ORDER.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    #[test]
    fn the_copy_order_switch_is_split_with_an_optional_bound() {
        for off in [None, Some(""), Some("0"), Some("1"), Some("keep"), Some("split:"), Some("split:0"), Some("split:x"), Some("splits")] {
            assert_eq!(copy_order(off), None, "{off:?}");
        }
        assert_eq!(copy_order(Some("split")), Some(usize::MAX));
        assert_eq!(copy_order(Some(" split ")), Some(usize::MAX));
        assert_eq!(copy_order(Some("split:256")), Some(256));
        assert_eq!(copy_order(Some("split:65536")), Some(65536));
    }

    #[test]
    fn the_size_query_switch_is_all_programs_or_a_list_of_hashes() {
        assert_eq!(uav_size(None), (false, vec![]));
        assert_eq!(uav_size(Some("")), (false, vec![]));
        assert_eq!(uav_size(Some("0")), (false, vec![]));
        assert_eq!(uav_size(Some("1")), (true, vec![]));
        assert_eq!(uav_size(Some("yes")), (false, vec![]));
        let two = vec!["0123456789abcdef".to_owned(), "fedcba9876543210".to_owned()];
        assert_eq!(uav_size(Some("0123456789ABCDEF, fedcba9876543210")), (false, two));
        // A list with a wrong entry is no list: nothing is turned on.
        assert_eq!(uav_size(Some("0123456789abcdef,1")), (false, vec![]));
    }

    #[test]
    fn the_whole_wave_lds_list_is_every_program_unless_it_names_some() {
        assert_eq!(whole_wave_lds(None), None);
        assert_eq!(whole_wave_lds(Some("")), None);
        assert_eq!(whole_wave_lds(Some(" ")), None);
        assert_eq!(whole_wave_lds(Some("0")), Some(vec![]));
        let two = vec!["0011223344556677".to_owned(), "8899aabbccddeeff".to_owned()];
        assert_eq!(whole_wave_lds(Some("0011223344556677, 8899AABBCCDDEEFF")), Some(two));
        // A list with a wrong entry is no list: every program, as unset.
        assert_eq!(whole_wave_lds(Some("0011223344556677,1")), None);
    }

    #[test]
    fn the_heap_sync_ahead_is_off_unless_asked_and_takes_its_pause() {
        assert_eq!(heap_sync_pause(None), None);
        assert_eq!(heap_sync_pause(Some("")), None);
        assert_eq!(heap_sync_pause(Some("0")), None);
        assert_eq!(heap_sync_pause(Some("1")), Some(8));
        assert_eq!(heap_sync_pause(Some("yes")), Some(8));
        assert_eq!(heap_sync_pause(Some("4")), Some(4));
        assert_eq!(heap_sync_pause(Some("1000")), Some(1000));
    }

    #[test]
    fn the_heap_locks_are_one_and_uncounted_unless_asked() {
        assert_eq!(heap_locks(None), [false, false]);
        assert_eq!(heap_locks(Some("")), [false, false]);
        assert_eq!(heap_locks(Some("0")), [false, false]);
        assert_eq!(heap_locks(Some("count")), [false, true]);
        assert_eq!(heap_locks(Some("1")), [true, true]);
        assert_eq!(heap_locks(Some("yes")), [true, true]);
    }

    #[test]
    fn a_heap_sync_has_one_thread_unless_asked_and_the_locks_are_split() {
        for value in [None, Some(""), Some("0"), Some("1"), Some("yes"), Some("-3")] {
            assert_eq!(heap_sync_threads(value, true, 8), 1, "{value:?}");
        }
        assert_eq!(heap_sync_threads(Some("2"), true, 8), 2);
        assert_eq!(heap_sync_threads(Some(" 4 "), true, 8), 4);
        assert_eq!(heap_sync_threads(Some("64"), true, 8), 8);
        for value in [None, Some("1"), Some("4"), Some("64")] {
            assert_eq!(heap_sync_threads(value, false, 8), 1, "{value:?} without the split locks");
        }
    }

    #[test]
    fn the_quick_sync_switch_names_its_parts() {
        for default in [false, true] {
            assert_eq!(quick(Some("0"), default), [false, false]);
            assert_eq!(quick(Some("maps"), default), [true, false]);
            assert_eq!(quick(Some("views"), default), [false, true]);
            assert_eq!(quick(Some("1"), default), [true, true]);
            assert_eq!(quick(None, default), [default, default]);
            assert_eq!(quick(Some("both"), default), [default, default]);
        }
    }

    #[test]
    fn a_switch_is_off_at_0_on_at_1_and_else_the_default() {
        for default in [false, true] {
            assert!(!setting(Some("0"), default));
            assert!(setting(Some("1"), default));
            assert_eq!(setting(None, default), default);
            assert_eq!(setting(Some(""), default), default);
            assert_eq!(setting(Some("yes"), default), default);
        }
    }

    #[test]
    fn the_lock_writers_switch_has_three_states() {
        for default in [false, true] {
            assert_eq!(writers(Some("0"), default), [false, false]);
            assert_eq!(writers(Some("helpers"), default), [true, false]);
            assert_eq!(writers(Some("1"), default), [true, true]);
            assert_eq!(writers(None, default), [default, default]);
            assert_eq!(writers(Some("keys"), default), [default, default]);
        }
    }

    /// Every combination of the settings is a key of its own; all off is
    /// the key without them; early depth alone is what it was before the
    /// lock settings came, the three of them without the LDS order what
    /// they were before it came, and all four without the exchange what
    /// they were before that came; and every key without the walk is what
    /// it was before the walk came.
    #[test]
    fn metal_bounds_off_respects_gpu_family() {
        use super::metal_bounds_off_for_family;
        assert!(!metal_bounds_off_for_family(None, None, Some(1007)), "M1 Apple7 defaults bounds ON");
        assert!(!metal_bounds_off_for_family(None, None, Some(1008)), "M2 Apple8 defaults bounds ON");
        assert!(!metal_bounds_off_for_family(None, None, Some(1009)), "M3/M4 Apple9 defaults bounds ON");
        assert!(metal_bounds_off_for_family(None, None, Some(1010)), "M5 Apple10 defaults bounds OFF");
        assert!(metal_bounds_off_for_family(None, None, Some(1011)), "Apple11+ defaults bounds OFF");
        assert!(metal_bounds_off_for_family(None, Some("0"), Some(1008)), "explicit bounds=0 overrides family");
        assert!(!metal_bounds_off_for_family(None, Some("1"), Some(1010)), "explicit bounds=1 overrides family");
        assert!(!metal_bounds_off_for_family(Some("1"), Some("0"), Some(1010)), "IR flags bit 0 overrides bounds=0");
        assert!(metal_bounds_off_for_family(Some("0"), Some("1"), Some(1007)), "IR flags bit 0 clear overrides bounds=1");
    }

    #[test]
    fn each_combination_of_settings_has_cache_entries_of_its_own() {
        let build = [7u8; 32];
        assert_eq!(
            key(&build, false, [false, false], false, false, false, false),
            build
        );
        let of = |build: &[u8; 32], n: u8| {
            key(
                build,
                n & 1 != 0,
                [n & 2 != 0, n & 4 != 0],
                n & 8 != 0,
                n & 16 != 0,
                n & 32 != 0,
                n & 64 != 0,
            )
        };
        let mut keys = std::collections::HashSet::new();
        for n in 0..128u8 {
            let k = of(&build, n);
            assert_eq!(k, of(&build, n));
            keys.insert(k);
            // Over another build (other settings, another translator).
            assert!(n == 0 || k != of(&[8u8; 32], n));
        }
        assert_eq!(keys.len(), 128);
        // The exchange and the level-0 size query, as before the walk.
        let mut two = blake3::Hasher::new();
        two.update(&build);
        two.update(b"halves exchange");
        two.update(b"uav size level 0");
        assert_eq!(of(&build, 48), *two.finalize().as_bytes());
        two = blake3::Hasher::new();
        two.update(&build);
        two.update(b"halves exchange");
        two.update(b"halves walk");
        assert_eq!(of(&build, 80), *two.finalize().as_bytes());
        let mut early = blake3::Hasher::new();
        early.update(&build);
        early.update(b"early depth");
        assert_eq!(
            key(&build, true, [false, false], false, false, false, false),
            *early.finalize().as_bytes()
        );
        let mut four = blake3::Hasher::new();
        four.update(&build);
        four.update(b"early depth");
        four.update(b"atomic lock helpers");
        four.update(b"atomic lock keys");
        four.update(b"lds order");
        assert_eq!(of(&build, 15), *four.finalize().as_bytes());
        let mut three = blake3::Hasher::new();
        three.update(&build);
        three.update(b"early depth");
        three.update(b"atomic lock helpers");
        three.update(b"atomic lock keys");
        assert_eq!(of(&build, 7), *three.finalize().as_bytes());
    }
}

#[cfg(test)]
mod metal_rt_tests {
    use super::{metal_rt_decode_setting, metal_rt_setting};

    #[test]
    fn the_decode_passes_are_on_unless_turned_off() {
        assert!(metal_rt_decode_setting(None));
        assert!(metal_rt_decode_setting(Some("1")));
        assert!(metal_rt_decode_setting(Some("")));
        assert!(!metal_rt_decode_setting(Some("0")));
        assert!(!metal_rt_decode_setting(Some(" 0 ")));
    }

    #[test]
    fn metal_structures_need_their_switch_and_the_builder() {
        assert!(metal_rt_setting(Some("1"), Some("1")));
        assert!(metal_rt_setting(Some("1 "), Some("keep")));
        assert!(!metal_rt_setting(Some("1"), None));
        assert!(!metal_rt_setting(Some("1"), Some("0")));
        assert!(!metal_rt_setting(None, Some("1")));
        assert!(!metal_rt_setting(Some("0"), Some("1")));
        assert!(metal_rt_setting(Some("only"), Some("1")));
        assert!(metal_rt_setting(Some(" only"), None));
    }
}

#[cfg(test)]
mod early_compute_opt_tests {
    use super::{
        early_compute_opt_from, ind_compute_opt_from, m4_defer_clears_from, m4_tex_blit_ov_from,
        mid_compute_opt_from,
    };

    #[test]
    fn parses_early_compute_opt_modes_with_safe_off_default() {
        assert_eq!(early_compute_opt_from(None), 0);
        assert_eq!(early_compute_opt_from(Some("")), 0);
        assert_eq!(early_compute_opt_from(Some("0")), 0);
        assert_eq!(early_compute_opt_from(Some("off")), 0);
        assert_eq!(early_compute_opt_from(Some("false")), 0);
        assert_eq!(early_compute_opt_from(Some("1")), 1);
        assert_eq!(early_compute_opt_from(Some(" ON ")), 1);
        assert_eq!(early_compute_opt_from(Some("true")), 1);
        assert_eq!(early_compute_opt_from(Some("2")), 2);
        assert_eq!(early_compute_opt_from(Some(" SORT ")), 2);
        assert_eq!(early_compute_opt_from(Some("3")), 0);
        assert_eq!(early_compute_opt_from(Some("bogus")), 0);
    }

    #[test]
    fn parses_mid_compute_opt_modes_with_safe_off_default() {
        assert_eq!(mid_compute_opt_from(None), 0);
        assert_eq!(mid_compute_opt_from(Some("")), 0);
        assert_eq!(mid_compute_opt_from(Some("0")), 0);
        assert_eq!(mid_compute_opt_from(Some("off")), 0);
        assert_eq!(mid_compute_opt_from(Some("1")), 1);
        assert_eq!(mid_compute_opt_from(Some(" ON ")), 1);
        assert_eq!(mid_compute_opt_from(Some("t1")), 1);
        assert_eq!(mid_compute_opt_from(Some("2")), 2);
        assert_eq!(mid_compute_opt_from(Some(" ALL ")), 2);
        assert_eq!(mid_compute_opt_from(Some("t2")), 2);
        assert_eq!(mid_compute_opt_from(Some("3")), 0);
        assert_eq!(mid_compute_opt_from(Some("bogus")), 0);
    }

    #[test]
    fn parses_ind_compute_opt_with_safe_off_default() {
        assert!(!ind_compute_opt_from(None));
        assert!(!ind_compute_opt_from(Some("")));
        assert!(!ind_compute_opt_from(Some("0")));
        assert!(!ind_compute_opt_from(Some("off")));
        assert!(!ind_compute_opt_from(Some("false")));
        assert!(!ind_compute_opt_from(Some("2")));
        assert!(!ind_compute_opt_from(Some("bogus")));
        assert!(ind_compute_opt_from(Some("1")));
        assert!(ind_compute_opt_from(Some(" ON ")));
        assert!(ind_compute_opt_from(Some("true")));
    }

    #[test]
    fn parses_m4_defer_clears_with_safe_off_default() {
        assert!(!m4_defer_clears_from(None));
        assert!(!m4_defer_clears_from(Some("")));
        assert!(!m4_defer_clears_from(Some("0")));
        assert!(!m4_defer_clears_from(Some("off")));
        assert!(!m4_defer_clears_from(Some("false")));
        assert!(!m4_defer_clears_from(Some("2")));
        assert!(!m4_defer_clears_from(Some("bogus")));
        assert!(m4_defer_clears_from(Some("1")));
        assert!(m4_defer_clears_from(Some(" ON ")));
        assert!(m4_defer_clears_from(Some("TRUE")));
    }

    #[test]
    fn parses_m4_tex_blit_ov_with_safe_off_default() {
        assert!(!m4_tex_blit_ov_from(None));
        assert!(!m4_tex_blit_ov_from(Some("")));
        assert!(!m4_tex_blit_ov_from(Some("0")));
        assert!(!m4_tex_blit_ov_from(Some("off")));
        assert!(!m4_tex_blit_ov_from(Some("false")));
        assert!(!m4_tex_blit_ov_from(Some("2")));
        assert!(!m4_tex_blit_ov_from(Some("bogus")));
        assert!(m4_tex_blit_ov_from(Some("1")));
        assert!(m4_tex_blit_ov_from(Some(" ON ")));
        assert!(m4_tex_blit_ov_from(Some("true")));
    }
}
