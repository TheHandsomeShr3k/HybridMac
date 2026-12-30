//! Fences: a 64-bit value and the events waiting for it, moved by the
//! title's Signals and its queues' (once the work before them has run).
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::object::{self, E_NOTIMPL, FENCE, HRESULT, Iid, Object, S_OK, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

pub(crate) const FENCE_IIDS: [Iid; 5] = [
    guid(
        0x0a753dcf,
        0xc4d8,
        0x4b91,
        [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
    ),
    // ID3D12Fence1.
    guid(
        0x433685fe,
        0xe22b,
        0x4ca0,
        [0xa8, 0xdb, 0xb5, 0xb4, 0xf4, 0xdd, 0x0e, 0x4a],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Fence {
    object: Object,
    /// Titles also read it straight from memory, at the fence's GPU
    /// address.
    value: AtomicU64,
    flags: u32,
    /// Events to set once the value reaches theirs (handles as integers),
    /// and since when.
    waiters: Mutex<Vec<(u64, usize, std::time::Instant)>>,
}

#[cfg(windows)]
impl Drop for Fence {
    fn drop(&mut self) {
        sleep::gone(&raw const self.value as usize);
    }
}

fn fence<'a>(this: This) -> &'a Fence {
    // SAFETY: called from fence methods only.
    unsafe { &*this.cast::<Fence>() }
}

pub(crate) extern "system" fn create(
    _: This,
    initial: u64,
    flags: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::debug!(initial, flags, "fence");
    let fence = Box::new(Fence {
        object: Object::new(&FUNCTIONS),
        value: AtomicU64::new(initial),
        flags,
        waiters: Mutex::new(Vec::new()),
    });
    #[cfg(windows)]
    sleep::made(&raw const fence.value as usize);
    object::hand_out(FENCE, fence, iid, &FENCE_IIDS, out)
}

fn set_event(event: usize) {
    #[cfg(windows)]
    if crate::title_events::on() {
        crate::title_events::set(event as *mut c_void);
    } else {
        // SAFETY: the title passed an event handle.
        unsafe { windows_sys::Win32::System::Threading::SetEvent(event as *mut c_void) };
    }
    #[cfg(not(windows))]
    let _ = event;
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        FENCE,
        iid,
        object::is(iid, &FENCE_IIDS).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Fence>(this)
}
extern "system" fn completed(this: This) -> u64 {
    // A title polling for a value: held work that may run now does first.
    crate::queue::pump_held_if_free(crate::queue::Why::Fence);
    fence(this).value.load(Ordering::Acquire)
}
extern "system" fn set_event_on_completion(this: This, value: u64, event: *mut c_void) -> HRESULT {
    crate::queue::pump_held_if_free(crate::queue::Why::Fence);
    let fence = fence(this);
    // A wait with no event blocks until the value is reached: a Signal that
    // stands behind a submission left to the host GPU
    // (`crate::host::unwaited::signal_behind`) moves the fence once that
    // submission is finished, here if nothing has yet.
    #[cfg(windows)]
    if event.is_null() && fence.value.load(Ordering::Acquire) < value {
        crate::host::unwaited::settle(crate::host::unwaited::By::Signal);
    }
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    if fence.value.load(Ordering::Acquire) >= value {
        if !event.is_null() {
            set_event(event as usize);
        }
        return S_OK;
    }
    if event.is_null() {
        // shortcut: a null event means "block until reached"; nothing can
        // reach it while no GPU work runs, so fail instead of hanging.
        tracing::warn!(value, "blocking fence wait not implemented");
        return E_NOTIMPL;
    }
    waiters.push((value, event as usize, std::time::Instant::now()));
    S_OK
}
/// The title's Signal from the CPU: what queues hold behind a Wait for it
/// may run now (`crate::hold`).
extern "system" fn signal(this: This, value: u64) -> HRESULT {
    let hr = set(this, value);
    crate::queue::pump_held(crate::queue::Why::Fence);
    hr
}

/// Moves a fence to `value` and wakes the events waiting for it (a queue's
/// Signal, when the work before it has run).
pub(crate) fn set(this: This, value: u64) -> HRESULT {
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    fence.value.store(value, Ordering::Release);
    #[cfg(windows)]
    let at = &raw const fence.value as usize;
    waiters.retain(|&(wanted, event, since)| {
        let reached = wanted <= value;
        if reached {
            set_event(event);
            WAITED.0.fetch_add(1, Ordering::Relaxed);
            WAITED.1.fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
        }
        !reached
    });
    drop(waiters);
    #[cfg(windows)]
    sleep::moved(at);
    S_OK
}

/// macOS port: `WINMAC_FENCE_SLEEP=1` (off unless set): a title thread that watches a fence's value in memory
/// (`monitorx`/`mwaitx`, translated by `winmac_loader::mwaitx`) sleeps on that address until [`set`] moves the fence.
/// Without it the thread looks every 50 us for as long as the GPU works: 64 pauses, a timer and two thread switches each.
///
/// [`set`] is the only place that moves a fence, so whoever watches a live fence is woken. For any other address
/// [`sleep::on_address`] says no, and the loader looks every 50 us as before. A sleep ends after 1 ms at the latest;
/// the title then looks again itself, as it does after every `mwaitx`.
///
/// `WINMAC_FENCE_SLEEP_WECHSEL=N`, for measuring: off, on, on, off, ... for N seconds each (-N: on first); every change
/// is told, with the host's clock in nanoseconds (what `rdtsc` counts under Rosetta).
#[cfg(windows)]
pub mod sleep {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::{Relaxed, SeqCst}, fence};
    use windows_sys::Win32::System::Threading::{WaitOnAddress, WakeByAddressAll};

    /// The addresses of live fences' values (0: free), and up to where they stand. A fence that finds no place is
    /// watched as before.
    static LIVE: [AtomicUsize; 1024] = [const { AtomicUsize::new(0) }; 1024];
    static UP_TO: AtomicUsize = AtomicUsize::new(0);
    static SLEEPERS: AtomicU32 = AtomicU32::new(0);
    /// Waits, those on something that is no fence, sleeps that ended with the fence moved, and those that ran out.
    static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

    const LONGEST_MS: u32 = 1;
    const TELL_EVERY: u64 = 20_000;

    pub fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| crate::switch::on("WINMAC_FENCE_SLEEP"))
    }

    pub(super) fn made(at: usize) {
        if !on() {
            return;
        }
        for (i, place) in LIVE.iter().enumerate() {
            if place.compare_exchange(0, at, SeqCst, Relaxed).is_ok() {
                UP_TO.fetch_max(i + 1, SeqCst);
                return;
            }
        }
    }

    pub(super) fn gone(at: usize) {
        if on() && let Some(place) = LIVE[..UP_TO.load(SeqCst)].iter().find(|p| p.load(Relaxed) == at) {
            place.store(0, SeqCst);
            moved(at);
        }
    }

    /// The fence whose value is at `at` has moved. Paired with [`on_address`]: here the value is written, then the
    /// sleepers are looked for; there the sleeper counts itself, then looks at the value. One of the two sees the other.
    pub(super) fn moved(at: usize) {
        if !on() {
            return;
        }
        fence(SeqCst);
        if SLEEPERS.load(SeqCst) != 0 {
            // SAFETY: only compares the address, never reads there.
            unsafe { WakeByAddressAll(at as *const _) };
        }
    }

    #[inline]
    fn monotonic_ns() -> u64 {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: reads the time stamp counter.
        unsafe {
            std::arch::x86_64::_rdtsc()
        }
        #[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
        {
            // SAFETY: CNTVCT_EL0 and CNTFRQ_EL0 are user-readable ARM64 system counter registers.
            let (ticks, freq): (u64, u64) = unsafe {
                let ticks: u64;
                let freq: u64;
                std::arch::asm!(
                    "mrs {}, cntvct_el0",
                    "mrs {}, cntfrq_el0",
                    out(reg) ticks,
                    out(reg) freq,
                    options(nomem, nostack, preserves_flags),
                );
                (ticks, freq)
            };
            if freq == 0 {
                return 0;
            }
            ((u128::from(ticks) * 1_000_000_000) / u128::from(freq)) as u64
        }
    }

    fn resting() -> bool {
        static EVERY: OnceLock<i64> = OnceLock::new();
        static START: OnceLock<u64> = OnceLock::new();
        static LAST: AtomicU32 = AtomicU32::new(2);
        let every = *EVERY.get_or_init(|| std::env::var("WINMAC_FENCE_SLEEP_WECHSEL").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0));
        if every == 0 {
            return false;
        }
        let now = monotonic_ns();
        let on = turn(now.saturating_sub(*START.get_or_init(|| now)), every);
        if LAST.swap(u32::from(on), SeqCst) != u32::from(on) {
            println!("winmac fence: pid {} wechsel an={} uptime {now} ns", std::process::id(), u32::from(on));
        }
        !on
    }

    /// Whether the switch works `ns` after the start: off, on, on, off, ... `every` seconds each, the other way round if negative.
    pub(crate) fn turn(ns: u64, every: i64) -> bool {
        (((ns / 1_000_000_000 / every.unsigned_abs() + 1) >> 1) & 1 == 1) != (every < 0)
    }

    /// Sleeps while the fence's value at `at` is still `old`. `false`: not a live fence's value (or resting), nothing was done.
    pub fn on_address(at: usize, old: u64) -> bool {
        up_to(at, old, LONGEST_MS)
    }

    pub(super) fn up_to(at: usize, old: u64, ms: u32) -> bool {
        if !on() || resting() {
            return false;
        }
        let n = COUNTS[0].fetch_add(1, Relaxed) + 1;
        if n % TELL_EVERY == 0 {
            let [_, other, moved, out] = COUNTS.each_ref().map(|c| c.load(Relaxed));
            // Not `println!`: on a full disk that would end the game, from inside one of its own threads.
            let _ = std::io::Write::write_fmt(
                &mut std::io::stdout(),
                format_args!("winmac fence: {n} waits by address, {moved} ended by the fence, {out} ran out after {LONGEST_MS} ms, {other} watched something else\n"),
            );
        }
        if !LIVE[..UP_TO.load(SeqCst)].iter().any(|p| p.load(Relaxed) == at) {
            COUNTS[1].fetch_add(1, Relaxed);
            return false;
        }
        SLEEPERS.fetch_add(1, SeqCst);
        // SAFETY: the title watches this address itself and reads it right after; `old` is as long as the value.
        let moved = unsafe { WaitOnAddress(at as *const _, (&raw const old).cast(), size_of::<u64>(), ms) } != 0;
        SLEEPERS.fetch_sub(1, SeqCst);
        COUNTS[if moved { 2 } else { 3 }].fetch_add(1, Relaxed);
        true
    }
}

/// Events the title waited on for a fence value, and their summed waits in
/// microseconds (the held-work frame line: work held back shows here as the
/// title's own waits).
static WAITED: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));

/// Events set since the last call and how long they waited, summed.
pub(crate) fn take_waited() -> (u64, std::time::Duration) {
    let n = WAITED.0.swap(0, Ordering::Relaxed);
    (n, std::time::Duration::from_micros(WAITED.1.swap(0, Ordering::Relaxed)))
}

/// mac: whether an event of the title's waits for the fence to reach
/// `value` or less (E5's counter, `crate::host::unwaited::flights::two`).
#[cfg(windows)]
pub(crate) fn awaited(this: This, value: u64) -> bool {
    fence(this)
        .waiters
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|&(wanted, _, _)| wanted <= value)
}

/// A fence's value.
pub(crate) fn value(this: This) -> u64 {
    fence(this).value.load(Ordering::Acquire)
}

/// Where a fence's value lives in memory (titles read it there too).
pub(crate) fn address(this: This) -> u64 {
    gpu_address(this)
}

/// Keeps a fence alive while a queue holds a Signal of it, until
/// [`let_go`].
pub(crate) fn keep(this: This) {
    object::add_ref(this);
}
pub(crate) fn let_go(this: This) {
    release(this);
}

extern "system" fn creation_flags(this: This) -> u32 {
    fence(this).flags
}
/// Where the value lives (GPU addresses are CPU addresses).
extern "system" fn gpu_address(this: This) -> u64 {
    (&raw const fence(this).value) as u64
}

/// IUnknown 3, object 4, device child 1, fence 3, fence 1 (2, a console
/// one among them).
pub(crate) static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<FENCE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = completed as *const (); // 0x40
    f[9] = set_event_on_completion as *const (); // 0x48
    f[10] = signal as *const (); // 0x50
    f[11] = creation_flags as *const (); // 0x58
    f[12] = gpu_address as *const (); // 0x60
    Table(f)
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::slot;

    #[cfg(windows)]
    #[test]
    fn signals_set_waiting_events() {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let mut f = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 1, 0, &FENCE_IIDS[0], &mut f), S_OK);
        assert_eq!(slot::<extern "system" fn(This) -> u64>(f, 0x40)(f), 1);
        // SAFETY: plain auto-reset event.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        assert!(!event.is_null());
        let wait = slot::<extern "system" fn(This, u64, *mut c_void) -> HRESULT>(f, 0x48);
        let signal = slot::<extern "system" fn(This, u64) -> HRESULT>(f, 0x50);
        assert_eq!(wait(f, 5, event), S_OK);
        // SAFETY: a valid event.
        assert_ne!(unsafe { WaitForSingleObject(event, 0) }, WAIT_OBJECT_0);
        assert_eq!(signal(f, 5), S_OK);
        // SAFETY: as above.
        assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_OBJECT_0);
        assert_eq!(wait(f, 5, event), S_OK, "already reached");
        // SAFETY: as above.
        assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_OBJECT_0);
        assert_eq!(wait(f, 9, std::ptr::null_mut()), E_NOTIMPL);
        // The title reads the value at the fence's address.
        let at = slot::<extern "system" fn(This) -> u64>(f, 0x60)(f);
        // SAFETY: the fence's value.
        assert_eq!(unsafe { *(at as *const u64) }, 5);
        // A new wait after a rewind uses the current fence value.
        assert_eq!(signal(f, 2), S_OK);
        assert_eq!(slot::<extern "system" fn(This) -> u64>(f, 0x40)(f), 2);
        assert_eq!(wait(f, 4, event), S_OK);
        // SAFETY: the event is still live.
        assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_TIMEOUT);
        assert_eq!(signal(f, 4), S_OK);
        // SAFETY: as above.
        assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_OBJECT_0);
        // SAFETY: ours.
        unsafe { CloseHandle(event) };
        assert_eq!(slot::<extern "system" fn(This) -> u32>(f, 0x10)(f), 0);
    }

    /// `WINMAC_FENCE_SLEEP`: every move of a fence reaches a thread that watches its value, at once and never lost.
    #[cfg(windows)]
    #[test]
    #[ignore = "alone, with --ignored: the switch is read once"]
    fn a_thread_that_watches_a_fence_sleeps_until_it_moves() {
        use std::time::{Duration, Instant};
        // SAFETY: before any other thread of this test asks; the switch is read once.
        unsafe { std::env::set_var("WINMAC_FENCE_SLEEP", "1") };
        assert!(sleep::on(), "run this test alone: the switch is read once");
        let mut f = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 0, 0, &FENCE_IIDS[0], &mut f), S_OK);
        let (at, this) = (address(f) as usize, f as usize);
        assert!(!sleep::on_address(at + 4096, 0), "no fence there");
        assert!(sleep::on_address(at, 77), "moved already: returns at once");
        let t = Instant::now();
        assert!(sleep::on_address(at, 0), "runs out");
        assert!(t.elapsed() >= Duration::from_micros(500) && t.elapsed() < Duration::from_millis(500));
        // Every round moves the fence once, 0 to 60 us after the sleeper set out: before it looks, while it goes to sleep,
        // and when it has long been asleep. A lost wake would sleep all five seconds.
        const ROUNDS: u64 = 100_000;
        let seen = AtomicU64::new(0);
        std::thread::scope(|s| {
            s.spawn(|| {
                for n in 1..=ROUNDS {
                    while seen.load(Ordering::Acquire) != n - 1 {
                        std::hint::spin_loop();
                    }
                    let due = Instant::now() + Duration::from_nanos((n * 7919) % 60_000);
                    while Instant::now() < due {
                        std::hint::spin_loop();
                    }
                    set(this as This, n);
                }
            });
            let (mut old, mut slept) = (0, 0);
            while old < ROUNDS {
                let t = Instant::now();
                assert!(sleep::up_to(at, old, 5_000));
                assert!(t.elapsed() < Duration::from_secs(3), "round {old}: the wake was lost");
                slept += u64::from(t.elapsed() > Duration::from_micros(20));
                old = value(this as This);
                seen.store(old, Ordering::Release);
            }
            println!("{ROUNDS} moves, {slept} of them after more than 20 us of sleep");
            assert!(slept > ROUNDS / 3);
        });
        assert_eq!(slot::<extern "system" fn(This) -> u32>(f, 0x10)(f), 0);
        assert!(!sleep::on_address(at, ROUNDS), "the fence is gone");
        let pattern = |every| (0..8).map(|s| sleep::turn(s * 10_000_000_000, every)).collect::<Vec<_>>();
        assert_eq!(pattern(10), [false, true, true, false, false, true, true, false]);
        assert_eq!(pattern(-10), [true, false, false, true, true, false, false, true]);
    }

    #[test]
    fn fence1_interface_is_created_and_queried() {
        const FENCE1_IID: Iid = guid(
            0x433685fe,
            0xe22b,
            0x4ca0,
            [0xa8, 0xdb, 0xb5, 0xb4, 0xf4, 0xdd, 0x0e, 0x4a],
        );
        type Query = extern "system" fn(This, *const Iid, *mut This) -> HRESULT;
        type Flags = extern "system" fn(This) -> u32;
        type Release = extern "system" fn(This) -> u32;

        // Direct creation as ID3D12Fence1, and GetCreationFlags at slot 0x58.
        let mut f1 = std::ptr::null();
        assert_eq!(create(std::ptr::null(), 3, 0x5, &FENCE1_IID, &mut f1), S_OK);
        assert!(!f1.is_null());
        assert_eq!(slot::<Flags>(f1, 0x58)(f1), 0x5);
        assert_eq!(slot::<Release>(f1, 0x10)(f1), 0);

        // QueryInterface from ID3D12Fence to ID3D12Fence1 returns the same object.
        let mut f = std::ptr::null();
        assert_eq!(
            create(std::ptr::null(), 0, 0x2, &FENCE_IIDS[0], &mut f),
            S_OK
        );
        let mut queried = std::ptr::null();
        assert_eq!(slot::<Query>(f, 0x00)(f, &FENCE1_IID, &mut queried), S_OK);
        assert_eq!(queried, f);
        assert_eq!(slot::<Flags>(queried, 0x58)(queried), 0x2);
        assert_eq!(slot::<Release>(queried, 0x10)(queried), 1);
        assert_eq!(slot::<Release>(f, 0x10)(f), 0);
    }
}
