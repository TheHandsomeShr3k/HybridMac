//! The console's audio decoder (`xapu.dll`): Opus packets in, float PCM out.
//!
//! A title connects once for one kind of processing, gets a block of memory
//! for its packets and output, and then queues per-stream commands
//! (activate, process, reset, deactivate) and dequeues one result per
//! command. We decode each command when it is queued, so its result is ready
//! at once; the order of results is the order of commands.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::Layout;
use std::cell::UnsafeCell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use opus_pure::OpusDecoder;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::CreateEventW;

use super::audio::short_locks;
use super::audio_watch::{self, Ours, Shared};
use super::xasync::{E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY};
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

mod census;
pub(crate) mod check;
mod memo;

const QUEUE_FULL: HRESULT = 0x8AC8_1000_u32 as i32;
/// No result yet, which titles poll for.
pub(crate) const PENDING_RESULTS: HRESULT = 0x8AC8_1001_u32 as i32;
const INVALID_COMMAND: HRESULT = 0x8AC8_1002_u32 as i32;
const INVALID_STREAM: HRESULT = 0x8AC8_1003_u32 as i32;
const ALREADY_ACTIVE: HRESULT = 0x8AC8_1005_u32 as i32;
const BAD_PACKET: HRESULT = 0x8AC8_1008_u32 as i32;

/// Processing kinds; only plain decoding is implemented.
const DECODE_OPUS: u32 = 1;

const ACTIVATE: u32 = 1;
const DEACTIVATE: u32 = 2;
const PROCESS: u32 = 3;
const NOTIFY: u32 = 4;
const RESET: u32 = 5;

/// Command option: signal the connection's event when the result is ready.
const SIGNAL: u32 = 1;
/// Connect options.
const DEINTERLEAVED_OUTPUT: u32 = 4;
const RESULT_EVENT: u32 = 8;

/// The longest Opus packet duration at 48 kHz (120 ms).
const MAX_FRAMES: usize = 5760;

#[repr(C)]
pub struct ConnectInput {
    process: u32,
    streams: u32,
    commands_per_stream: u32,
    memory: u32,
    frames_per_output: u32,
    options: u32,
}

#[repr(C)]
pub struct ConnectOutput {
    memory: *mut c_void,
    result_event: HANDLE,
}

/// What every command starts with, and what its result echoes.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct CommandId {
    kind: u32,
    stream: u32,
    sequence: u32,
    options: u32,
    context: u64,
}

#[repr(C, packed)]
struct Activate {
    id: CommandId,
    channels: u32,
    init_length: u32,
    init: *const c_void,
    start_pitch: f32,
    processing_length: u32,
    processing: *mut c_void,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Process {
    id: CommandId,
    pitch_ramp: f32,
    target_pitch: f32,
    first_frame: u32,
    frame_count: u32,
    input_length: u32,
    input: *const u8,
    output_length: u32,
    output: *mut u8,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct ApuResult {
    id: CommandId,
    state: u32,
    state_data: u64,
    usec: u64,
    error: HRESULT,
    frames: u32,
    output_length: u32,
    output: *mut u8,
    pitch: f32,
    input_length: u32,
    input: *const u8,
}

// SAFETY: the raw pointers are title addresses carried through, never
// dereferenced after the result is made.
unsafe impl Send for ApuResult {}

pub struct Connection {
    memory: *mut u8,
    layout: Layout,
    event: HANDLE,
    options: u32,
    per_stream: u32,
    state: Arc<Mutex<State>>,
    /// Sync-mode decoders + scratch (used only when `workers` is empty).
    sync: Mutex<SyncDecoders>,
    /// Sharded async worker channels (`stream % workers.len()`), dropped before
    /// joining `worker_threads` in `XApuDisconnect`.
    workers: Vec<Option<mpsc::Sender<WorkerJob>>>,
    worker_threads: Vec<JoinHandle<()>>,
    /// Each worker's results (`WINMAC_AUDIO_LOCKS=1`); empty: they go
    /// through `State::results`, under its lock.
    rings: Vec<Arc<ResultRing>>,
}

/// Results on their way from one worker to the title: the worker writes at
/// `put`, the title (one thread at a time, under the connection's lock) reads
/// at `taken`, and neither waits for the other.
struct ResultRing {
    slots: Box<[UnsafeCell<MaybeUninit<ApuResult>>]>,
    /// Results written and read so far; their difference is what waits.
    put: AtomicUsize,
    taken: AtomicUsize,
}

// SAFETY: a slot is written only by the worker, before it moves `put` past it
// (`Release`), and read only by the title, after it saw that (`Acquire`) and
// before it moves `taken` past it; the worker reuses it only after seeing that.
unsafe impl Sync for ResultRing {}

impl ResultRing {
    /// Room for `capacity` results: as many commands as may be unanswered.
    fn new(capacity: usize) -> Self {
        Self {
            slots: (0..capacity.max(1)).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect(),
            put: AtomicUsize::new(0),
            taken: AtomicUsize::new(0),
        }
    }

    /// The worker's side.
    fn push(&self, result: ApuResult) {
        let put = self.put.load(Ordering::Relaxed);
        // `queued` bounds the unanswered commands, so there is always room;
        // should that ever break, waiting is better than losing a result.
        while put.wrapping_sub(self.taken.load(Ordering::Acquire)) >= self.slots.len() {
            std::thread::yield_now();
        }
        // SAFETY: the worker's slot, see above.
        unsafe { (*self.slots[put % self.slots.len()].get()).write(result) };
        self.put.store(put.wrapping_add(1), Ordering::Release);
    }

    /// The title's side.
    fn pop(&self) -> Option<ApuResult> {
        let taken = self.taken.load(Ordering::Relaxed);
        if self.put.load(Ordering::Acquire) == taken {
            return None;
        }
        // SAFETY: written before `put` moved past it, see above.
        let result = unsafe { (*self.slots[taken % self.slots.len()].get()).assume_init_read() };
        self.taken.store(taken.wrapping_add(1), Ordering::Release);
        Some(result)
    }

    fn len(&self) -> usize {
        self.put.load(Ordering::Acquire).wrapping_sub(self.taken.load(Ordering::Relaxed))
    }
}

struct SyncDecoders {
    streams: Vec<Option<Decoder>>,
    pcm: Vec<f32>,
}

struct State {
    stream_count: usize,
    /// Results not yet dequeued, per stream.
    queued: Vec<u32>,
    results: VecDeque<ApuResult>,
    commands: u32,
    dequeued: u32,
}

enum JobPayload {
    Activate { channels: u32 },
    Deactivate,
    Reset,
    Notify,
    Process {
        first_frame: u32,
        frame_count: u32,
        input_length: u32,
        input: usize,
        output_length: u32,
        output: usize,
    },
}

struct WorkerJob {
    id: CommandId,
    payload: JobPayload,
    /// When it was queued, where the watch is on (`audio_watch`).
    queued: u64,
}

/// Opus decoding on worker threads, off the title's audio mixer thread
/// (`WINMAC_APU_ASYNC`, on by default; `WINMAC_APU_WORKERS=<n>`, at most 8,
/// sets how many, 4 by default). Set `WINMAC_APU_ASYNC=0` to decode every
/// command synchronously on the caller's thread before `XApuEnqueueCommand`
/// returns.
fn parse_async_worker_count(async_env: Option<&str>, workers_env: Option<&str>) -> usize {
    if async_env.is_some_and(|v| v.trim() == "0") {
        return 0;
    }
    if let Some(raw) = workers_env
        && let Ok(n) = raw.trim().parse::<usize>()
    {
        return n.min(8);
    }
    4
}

fn async_worker_count() -> usize {
    if std::env::var_os("WINMAC_APU_ASYNC")
        .is_some_and(|v| v.as_encoded_bytes().trim_ascii() == b"0")
    {
        return 0;
    }
    parse_async_worker_count(
        None,
        std::env::var("WINMAC_APU_WORKERS").ok().as_deref(),
    )
}

/// Promotes the calling real-time audio thread once to `THREAD_PRIORITY_HIGHEST`
/// and, through the Metal bridge, to a Mach real-time or precedence policy
/// (Wine's priorities do not reach macOS's scheduler), so it is not starved
/// by streaming, shader compilation or rendering threads.
/// `WINMAC_AUDIO_PRIORITY=1` turns it on; `WINMAC_AUDIO_RT=0` then keeps
/// the mixer off the real-time policy.
pub(crate) fn promote_audio_thread(role: &'static str) {
    super::sleep_direct::mark_audio_thread();
    // `WINMAC_THREAD_CLASS`, `WINMAC_THREAD_BIND`.
    #[cfg(windows)]
    {
        use winmac_gpu::thread_class::{Group, enter};
        enter(match role {
            "apu-worker" | "dsp-worker" => Group::Apu,
            "xma-decoder" => Group::Xma,
            _ => Group::Mixer,
        });
    }
    #[cfg(windows)]
    {
        if matches!(role, "apu-worker" | "xma-decoder" | "dsp-worker") && raise_helper_thread(role) {
            return;
        }
        static ENABLED: OnceLock<bool> = OnceLock::new();
        if !*ENABLED.get_or_init(|| {
            std::env::var_os("WINMAC_AUDIO_PRIORITY").is_some_and(|v| v == "1")
        }) {
            return;
        }
        thread_local! {
            static PROMOTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        PROMOTED.with(|done| {
            if done.get() {
                return;
            }
            done.set(true);
            use windows_sys::Win32::System::Threading::{
                GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
            };
            // SAFETY: elevates only the calling thread to `THREAD_PRIORITY_HIGHEST`.
            let ok = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) } != 0;
            let realtime = matches!(role, "apu-mixer" | "apu-caller" | "dsp-caller")
                && std::env::var_os("WINMAC_AUDIO_RT").is_none_or(|v| v != "0");
            let (qos_ok, qos_status, qos_rc, rt_kr) = winmac_gpu::promote_current_thread_qos(realtime);
            // SAFETY: plain query of calling thread's Windows TID.
            let tid = unsafe { GetCurrentThreadId() };
            tracing::info!(
                role,
                tid,
                ok,
                realtime,
                qos_ok,
                qos_status,
                qos_rc,
                rt_kr,
                "audio thread priority elevated"
            );
        });
    }
    #[cfg(not(windows))]
    let _ = role;
}

/// `WINMAC_AUDIO_RANK`: what our own audio threads (decoders, convolutions)
/// run at; `None`, the default, leaves them where they start, below the
/// title's render threads. `1` is 11.
fn parse_helper_priority(value: Option<&str>) -> Option<i32> {
    match value?.trim() {
        "1" => Some(11),
        v => v.parse().ok().filter(|p| (11..=15).contains(p)),
    }
}

#[cfg(windows)]
fn helper_priority() -> Option<i32> {
    static PRIORITY: OnceLock<Option<i32>> = OnceLock::new();
    *PRIORITY.get_or_init(|| parse_helper_priority(std::env::var("WINMAC_AUDIO_RANK").ok().as_deref()))
}

/// Raises the calling thread, a helper of ours, where `WINMAC_AUDIO_RANK` asks
/// for it; false where it does not.
#[cfg(windows)]
fn raise_helper_thread(role: &'static str) -> bool {
    let priority = helper_priority();
    if let Some(priority) = priority {
        raise_helper(role, priority);
    }
    priority.is_some()
}

/// Raises the calling thread, one of ours with a limit of its own to keep, to
/// Windows priority 11 to 15. `SetThreadPriority` knows none between 10
/// ("highest": the title's render threads) and 15 ("time critical": its
/// mixer), the call underneath does. Wine's server hands them to macOS as
/// ranks 45, 49, 54, 58 and 63; the title's own threads are not touched.
#[cfg(windows)]
pub(crate) fn raise_helper(role: &'static str, priority: i32) {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL,
    };
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSetInformationThread(thread: HANDLE, class: i32, data: *const c_void, length: u32) -> i32;
    }
    /// `ThreadPriority` of `THREADINFOCLASS`: the priority itself.
    const THREAD_PRIORITY: i32 = 2;
    // SAFETY: the calling thread's own priority; the value outlives the call.
    let ok = unsafe {
        let thread = GetCurrentThread();
        if priority >= 15 {
            SetThreadPriority(thread, THREAD_PRIORITY_TIME_CRITICAL) != 0
        } else {
            SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST) != 0
                && NtSetInformationThread(thread, THREAD_PRIORITY, (&raw const priority).cast(), 4) >= 0
        }
    };
    tracing::info!(role, priority, ok, "audio helper thread raised");
}

pub(crate) static DSP_DIAG_CMDS: AtomicU64 = AtomicU64::new(0);
pub(crate) static DSP_DIAG_US: AtomicU64 = AtomicU64::new(0);
pub(crate) static DSP_DIAG_MAX_US: AtomicU64 = AtomicU64::new(0);
static APU_QUEUE_FULL_TOTAL: AtomicU64 = AtomicU64::new(0);

pub(crate) fn audio_diag_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WINMAC_AUDIO_DIAG").is_some_and(|v| v == "1"))
}

/// `WINMAC_APU_DIAG_FAST=1` (Weg A Schritt 9, default off): removes `DIAG.lock()` and
/// `GetThreadTimes` from the Prio-63 audio thread; keeps `gap_max`, `over10`, and `qfull` atomic.
fn apu_diag_fast_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WINMAC_APU_DIAG_FAST").is_some_and(|v| v == "1"))
}

static FAST_EPOCH: OnceLock<Instant> = OnceLock::new();
static FAST_WINDOW_START_NS: AtomicU64 = AtomicU64::new(0);
static FAST_LAST_POLL_NS: AtomicU64 = AtomicU64::new(0);
static FAST_POLLS: AtomicU64 = AtomicU64::new(0);
static FAST_GAP_MAX_US: AtomicU64 = AtomicU64::new(0);
static FAST_OVER_6MS: AtomicU64 = AtomicU64::new(0);
static FAST_OVER_10MS: AtomicU64 = AtomicU64::new(0);
static FAST_OPUS_CMDS: AtomicU64 = AtomicU64::new(0);
static FAST_OPUS_US: AtomicU64 = AtomicU64::new(0);
static FAST_OPUS_MAX_US: AtomicU64 = AtomicU64::new(0);
static FAST_OPUS_TID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static FAST_LAST_QFULL_TOTAL: AtomicU64 = AtomicU64::new(0);

#[inline]
fn fast_now_ns() -> u64 {
    FAST_EPOCH.get_or_init(Instant::now).elapsed().as_nanos().max(1) as u64
}

#[inline]
fn fast_record_poll(tid: u32) {
    let now_ns = fast_now_ns();
    let prev_ns = FAST_LAST_POLL_NS.swap(now_ns, Ordering::Relaxed);
    if prev_ns != 0 && now_ns > prev_ns {
        let gap_us = (now_ns - prev_ns) / 1_000;
        FAST_GAP_MAX_US.fetch_max(gap_us, Ordering::Relaxed);
        if gap_us > 6_000 {
            FAST_OVER_6MS.fetch_add(1, Ordering::Relaxed);
        }
        if gap_us > 10_000 {
            FAST_OVER_10MS.fetch_add(1, Ordering::Relaxed);
        }
    }
    FAST_POLLS.fetch_add(1, Ordering::Relaxed);
    let win_start = FAST_WINDOW_START_NS.load(Ordering::Relaxed);
    if win_start == 0 {
        let _ = FAST_WINDOW_START_NS.compare_exchange(0, now_ns, Ordering::Relaxed, Ordering::Relaxed);
        return;
    }
    let span_ns = now_ns.saturating_sub(win_start);
    if span_ns >= 2_500_000_000
        && FAST_WINDOW_START_NS
            .compare_exchange(win_start, now_ns, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    {
        let span = span_ns as f64 / 1e9;
        let polls = FAST_POLLS.swap(0, Ordering::Relaxed);
        let gap_max_us = FAST_GAP_MAX_US.swap(0, Ordering::Relaxed);
        let over6 = FAST_OVER_6MS.swap(0, Ordering::Relaxed);
        let over10 = FAST_OVER_10MS.swap(0, Ordering::Relaxed);
        let opus_cmds = FAST_OPUS_CMDS.swap(0, Ordering::Relaxed);
        let opus_us = FAST_OPUS_US.swap(0, Ordering::Relaxed);
        let opus_max_us = FAST_OPUS_MAX_US.swap(0, Ordering::Relaxed);
        let opus_tid = FAST_OPUS_TID.load(Ordering::Relaxed);
        let dsp_cmds = DSP_DIAG_CMDS.swap(0, Ordering::Relaxed);
        let dsp_us = DSP_DIAG_US.swap(0, Ordering::Relaxed);
        let dsp_max_us = DSP_DIAG_MAX_US.swap(0, Ordering::Relaxed);
        let qfull_total = APU_QUEUE_FULL_TOTAL.load(Ordering::Relaxed);
        let prev_qfull = FAST_LAST_QFULL_TOTAL.swap(qfull_total, Ordering::Relaxed);
        let qfull = qfull_total.saturating_sub(prev_qfull);
        tracing::info!(
            span_s = format_args!("{span:.2}"),
            mixer_hz = format_args!("{:.1}", polls as f64 / span),
            polls,
            cpu_ms = "n/a",
            cpu_pct = "n/a",
            mixer_tid = tid,
            opus_tid,
            gap_max_ms = format_args!("{:.2}", gap_max_us as f64 / 1000.0),
            over6,
            over10,
            opus_cmds,
            opus_ms = format_args!("{:.1}", opus_us as f64 / 1000.0),
            opus_max_ms = format_args!("{:.2}", opus_max_us as f64 / 1000.0),
            dsp_cmds,
            dsp_ms = format_args!("{:.1}", dsp_us as f64 / 1000.0),
            dsp_max_ms = format_args!("{:.2}", dsp_max_us as f64 / 1000.0),
            qfull,
            qfull_total,
            "audio diag"
        );
    }
}

struct AudioDiag {
    window_start: Instant,
    last_poll: Option<Instant>,
    last_cpu_100ns: u64,
    polls: u64,
    gap_max_us: u64,
    over_6ms: u64,
    over_10ms: u64,
    opus_cmds: u64,
    opus_us: u64,
    opus_max_us: u64,
    opus_tid: u32,
    last_qfull_total: u64,
}

static DIAG: OnceLock<Mutex<AudioDiag>> = OnceLock::new();

fn diag() -> &'static Mutex<AudioDiag> {
    DIAG.get_or_init(|| {
        Mutex::new(AudioDiag {
            window_start: Instant::now(),
            last_poll: None,
            last_cpu_100ns: current_thread_cpu_100ns(),
            polls: 0,
            gap_max_us: 0,
            over_6ms: 0,
            over_10ms: 0,
            opus_cmds: 0,
            opus_us: 0,
            opus_max_us: 0,
            opus_tid: 0,
            last_qfull_total: 0,
        })
    })
}

fn take_qfull_diag(last_total: &mut u64) -> (u64, u64) {
    let total = APU_QUEUE_FULL_TOTAL.load(Ordering::Relaxed);
    let delta = total.saturating_sub(*last_total);
    *last_total = total;
    (delta, total)
}

fn current_thread_cpu_100ns() -> u64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
        let (mut c, mut e, mut k, mut u) = (
            FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
            FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
            FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
            FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
        );
        // SAFETY: queries the calling thread's kernel+user CPU time.
        if unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) } != 0 {
            let kt = (u64::from(k.dwHighDateTime) << 32) | u64::from(k.dwLowDateTime);
            let ut = (u64::from(u.dwHighDateTime) << 32) | u64::from(u.dwLowDateTime);
            return kt + ut;
        }
    }
    0
}

fn current_tid() -> u32 {
    #[cfg(windows)]
    // SAFETY: plain query of calling thread's Windows TID.
    return unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    #[cfg(not(windows))]
    0
}

fn lock(c: &Connection) -> std::sync::MutexGuard<'_, State> {
    audio_watch::lock(&c.state, Shared::Results)
}

pub extern "system" fn XApuConnect(
    input: *const ConnectInput,
    output: *mut ConnectOutput,
    handle: *mut *mut Connection,
) -> HRESULT {
    if input.is_null() || output.is_null() || handle.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null.
    let input = unsafe { &*input };
    if !(1..=500).contains(&input.streams)
        || !(1..=16).contains(&input.commands_per_stream)
        || input.memory == 0
    {
        return E_INVALIDARG;
    }
    if input.process != DECODE_OPUS {
        // shortcut: rate conversion (decode-convert, PCM convert) is not
        // implemented; add a resampler if a title connects for it.
        tracing::warn!(
            process = input.process,
            "audio decoder: processing kind not implemented"
        );
        return E_NOTIMPL;
    }
    if input.frames_per_output != 0 {
        return E_INVALIDARG;
    }
    let Ok(layout) = Layout::from_size_align(input.memory as usize, 16) else {
        return E_INVALIDARG;
    };
    // SAFETY: non-zero size.
    let memory = unsafe { std::alloc::alloc_zeroed(layout) };
    if memory.is_null() {
        return E_OUTOFMEMORY;
    }
    let event = if input.options & RESULT_EVENT != 0 {
        // SAFETY: plain auto-reset event, no name.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            // SAFETY: allocated above with `layout`.
            unsafe { std::alloc::dealloc(memory, layout) };
            return E_OUTOFMEMORY;
        }
        event
    } else {
        std::ptr::null_mut()
    };
    let streams = input.streams as usize;
    let worker_count = async_worker_count();
    tracing::info!(
        streams,
        memory = input.memory,
        options = input.options,
        async_workers = worker_count,
        "audio decoder connected"
    );
    let state = Arc::new(Mutex::new(State {
        stream_count: streams,
        queued: vec![0; streams],
        results: VecDeque::new(),
        commands: 0,
        dequeued: 0,
    }));
    let rings = result_rings(worker_count, streams, input.commands_per_stream);
    let (workers, worker_threads) = if worker_count > 0 {
        spawn_workers(worker_count, streams, input.options, event as usize, &state, &rings)
    } else {
        (Vec::new(), Vec::new())
    };
    let sync = Mutex::new(SyncDecoders {
        streams: if worker_count == 0 {
            (0..streams).map(|_| None).collect()
        } else {
            Vec::new()
        },
        pcm: if worker_count == 0 {
            vec![0f32; MAX_FRAMES * 2]
        } else {
            Vec::new()
        },
    });
    let connection = Box::new(Connection {
        memory,
        layout,
        event,
        options: input.options,
        per_stream: input.commands_per_stream,
        state,
        sync,
        workers,
        worker_threads,
        rings,
    });
    // SAFETY: checked non-null.
    unsafe {
        output.write(ConnectOutput {
            memory: memory.cast(),
            result_event: event,
        });
        handle.write(Box::into_raw(connection));
    }
    S_OK
}

/// A ring for each worker, big enough for every command its streams may have
/// unanswered; none unless `WINMAC_AUDIO_LOCKS=1`.
fn result_rings(worker_count: usize, streams: usize, per_stream: u32) -> Vec<Arc<ResultRing>> {
    if worker_count == 0 || !short_locks() {
        return Vec::new();
    }
    let capacity = streams.div_ceil(worker_count) * per_stream as usize;
    (0..worker_count).map(|_| Arc::new(ResultRing::new(capacity))).collect()
}

/// A stream's decoder at 48 kHz, see [`Decoder::new`].
enum Decoder {
    Plain(OpusDecoder),
    Fast(crate::kerne::OpusDecoder),
    /// The fast one behind a memory of packets (`WINMAC_APU_MEMO`, [`memo`]).
    Memo(memo::Stream),
    /// The plain one and one of the others, with room for that one's samples.
    Both(OpusDecoder, Box<Decoder>, Vec<f32>),
}

impl Decoder {
    /// `WINMAC_APU_FAST=1` (default off): the title's packets decode with
    /// `crate::opus`, our cut of opus-pure that gives the same samples, bit
    /// for bit, for less work. `check`: with both, see [`check`]. Where
    /// `WINMAC_KERNE` names `opus` and native code is there, it is native
    /// code that does this work, also without the other switch.
    fn new(channels: usize) -> Option<Decoder> {
        static WAY: OnceLock<Option<String>> = OnceLock::new();
        let way = WAY.get_or_init(|| {
            let way = std::env::var("WINMAC_APU_FAST").ok();
            tracing::info!(WINMAC_APU_FAST = ?way, "Opus decoder (1: our cut, check: both)");
            way
        });
        let plain = || OpusDecoder::new(48_000, channels).ok();
        let fast = || match memo::on() {
            Some(memory) if channels == 1 => memo::Stream::new(memory).map(Decoder::Memo),
            _ => crate::kerne::OpusDecoder::new(48_000, channels).ok().map(Decoder::Fast),
        };
        match way.as_deref() {
            Some("1") => fast(),
            Some("check") => Some(Decoder::Both(plain()?, Box::new(fast()?), Vec::new())),
            _ if crate::kerne::OpusDecoder::native() => fast(),
            _ => plain().map(Decoder::Plain),
        }
    }

    fn channels(&self) -> usize {
        match self {
            Decoder::Plain(d) | Decoder::Both(d, ..) => d.channels(),
            Decoder::Fast(d) => d.channels(),
            Decoder::Memo(_) => 1,
        }
    }

    fn reset(&mut self) {
        // Neither has a reason to fail.
        match self {
            Decoder::Plain(d) => _ = d.reset_state(),
            Decoder::Fast(d) => _ = d.reset_state(),
            Decoder::Memo(d) => d.reset(),
            Decoder::Both(a, b, _) => _ = (a.reset_state(), b.reset()),
        }
    }

    /// Frames decoded into `pcm`, `None` for a packet that is none.
    fn decode(&mut self, packet: &[u8], pcm: &mut [f32]) -> Option<usize> {
        match self {
            Decoder::Plain(d) => d.decode(packet, MAX_FRAMES, pcm).ok(),
            Decoder::Fast(d) => d.decode(packet, MAX_FRAMES, pcm).ok(),
            Decoder::Memo(d) => d.decode(packet, pcm),
            Decoder::Both(plain, fast, own) => {
                own.resize(pcm.len(), 0.0);
                let decoded = plain.decode(packet, MAX_FRAMES, pcm).ok();
                let again = fast.decode(packet, own);
                let samples = decoded.unwrap_or(0) * plain.channels();
                check::OPUS.note(decoded == again && check::same(&pcm[..samples], &own[..samples]));
                decoded
            }
        }
    }
}

fn spawn_workers(
    worker_count: usize,
    streams: usize,
    options: u32,
    event_addr: usize,
    state: &Arc<Mutex<State>>,
    rings: &[Arc<ResultRing>],
) -> (Vec<Option<mpsc::Sender<WorkerJob>>>, Vec<JoinHandle<()>>) {
    let mut senders = Vec::with_capacity(worker_count);
    let mut handles = Vec::with_capacity(worker_count);
    for idx in 0..worker_count {
        let (tx, rx) = mpsc::channel::<WorkerJob>();
        let state = Arc::clone(state);
        let ring = rings.get(idx).cloned();
        let handle = std::thread::Builder::new()
            .name(format!("winmac APU worker {idx}"))
            .spawn(move || {
                promote_audio_thread("apu-worker");
                // Each worker owns only `stream % worker_count == idx`, so quotient indexing
                // removes the `(worker_count - 1) / worker_count` structurally unreachable slots.
                let local_cap = streams.div_ceil(worker_count);
                let mut decoders: Vec<Option<Decoder>> = (0..local_cap).map(|_| None).collect();
                let mut pcm = vec![0f32; MAX_FRAMES * 2];
                while let Ok(job) = rx.recv() {
                    audio_watch::opus_started(job.queued);
                    let stream = job.id.stream as usize;
                    debug_assert_eq!(stream % worker_count, idx);
                    let slot = stream / worker_count;
                    let result = run_job(
                        job.id,
                        job.payload,
                        options,
                        &mut decoders[slot],
                        &mut pcm,
                    );
                    let bad = result.error != S_OK;
                    if let Some(ring) = &ring {
                        ring.push(result);
                    } else {
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        st.results.push_back(result);
                    }
                    audio_watch::opus_done(job.queued, bad);
                    if job.id.options & SIGNAL != 0 && event_addr != 0 {
                        // The event handle stays valid until `XApuDisconnect` joins workers.
                        super::own_events::signal(event_addr as HANDLE);
                    }
                }
            })
            .expect("spawn APU worker thread");
        senders.push(Some(tx));
        handles.push(handle);
    }
    (senders, handles)
}

fn run_job(
    id: CommandId,
    payload: JobPayload,
    options: u32,
    decoder: &mut Option<Decoder>,
    pcm: &mut Vec<f32>,
) -> ApuResult {
    let mut result = ApuResult {
        id,
        state: 0,
        state_data: 0,
        usec: 0,
        error: S_OK,
        frames: 0,
        output_length: 0,
        output: std::ptr::null_mut(),
        pitch: 1.0,
        input_length: 0,
        input: std::ptr::null(),
    };
    match payload {
        JobPayload::Activate { channels } => {
            let stream = id.stream;
            tracing::debug!(stream, channels, "Opus stream activated");
            if let Some(census) = census::on() {
                census.restart(stream);
            }
            result.error = if decoder.is_some() {
                ALREADY_ACTIVE
            } else if !(1..=2).contains(&channels) {
                E_INVALIDARG
            } else {
                match Decoder::new(channels as usize) {
                    Some(d) => {
                        *decoder = Some(d);
                        S_OK
                    }
                    None => E_INVALIDARG,
                }
            };
        }
        JobPayload::Deactivate => *decoder = None,
        JobPayload::Reset => {
            if let Some(d) = decoder {
                d.reset();
            }
            if let Some(census) = census::on() {
                census.restart(id.stream);
            }
        }
        JobPayload::Notify => {}
        JobPayload::Process {
            first_frame,
            frame_count,
            input_length,
            input,
            output_length,
            output,
        } => {
            let cmd = Process {
                id,
                pitch_ramp: 0.0,
                target_pitch: 0.0,
                first_frame,
                frame_count,
                input_length,
                input: input as *const u8,
                output_length,
                output: output as *mut u8,
            };
            match decoder {
                Some(d) => process(d, options, &cmd, pcm, &mut result),
                None => result.error = INVALID_STREAM,
            }
        }
    }
    result
}

pub extern "system" fn XApuDisconnect(handle: *mut Connection) -> HRESULT {
    if handle.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XApuConnect`; disconnected once.
    let mut connection = unsafe { Box::from_raw(handle) };
    // Close worker channels and wait for all in-flight jobs before freeing
    // `connection.memory` or closing `connection.event`.
    for tx in &mut connection.workers {
        tx.take();
    }
    for worker in connection.worker_threads.drain(..) {
        let _ = worker.join();
    }
    if !connection.event.is_null() {
        super::own_events::forget(connection.event);
        // SAFETY: our event.
        unsafe { CloseHandle(connection.event) };
    }
    // SAFETY: allocated in `XApuConnect` with this layout.
    unsafe { std::alloc::dealloc(connection.memory, connection.layout) };
    S_OK
}

pub extern "system" fn XApuEnqueueCommand(
    handle: *mut Connection,
    command: *const CommandId,
    total: *mut u32,
) -> HRESULT {
    if handle.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    promote_audio_thread("apu-caller");
    let _ours = Ours::enter();
    // SAFETY: a connection from `XApuConnect`; every command starts with an id.
    let (connection, id) = unsafe { (&*handle, command.read_unaligned()) };
    let payload = match id.kind {
        ACTIVATE => {
            // SAFETY: an activate command is this struct.
            let channels = unsafe { command.cast::<Activate>().read_unaligned() }.channels;
            JobPayload::Activate { channels }
        }
        DEACTIVATE => JobPayload::Deactivate,
        RESET => JobPayload::Reset,
        NOTIFY => JobPayload::Notify,
        PROCESS => {
            // SAFETY: a process command is this struct.
            let cmd = unsafe { command.cast::<Process>().read_unaligned() };
            JobPayload::Process {
                first_frame: cmd.first_frame,
                frame_count: cmd.frame_count,
                input_length: cmd.input_length,
                input: cmd.input as usize,
                output_length: cmd.output_length,
                output: cmd.output as usize,
            }
        }
        _ => return INVALID_COMMAND,
    };
    let stream = id.stream as usize;
    let is_process = id.kind == PROCESS;
    let t0 = (is_process && audio_diag_on()).then(Instant::now);

    let commands_after = {
        let mut state = lock(connection);
        if stream >= state.stream_count {
            return INVALID_STREAM;
        }
        if state.queued[stream] >= connection.per_stream {
            APU_QUEUE_FULL_TOTAL.fetch_add(1, Ordering::Relaxed);
            return QUEUE_FULL;
        }
        state.queued[stream] += 1;
        state.commands = state.commands.wrapping_add(1);
        state.commands
    };

    if !connection.workers.is_empty() {
        let idx = stream % connection.workers.len();
        if let Some(tx) = &connection.workers[idx] {
            let _ = tx.send(WorkerJob { id, payload, queued: audio_watch::stamp() });
        }
    } else {
        let result = {
            let mut sync = connection.sync.lock().unwrap_or_else(|e| e.into_inner());
            let SyncDecoders { streams, pcm } = &mut *sync;
            run_job(id, payload, connection.options, &mut streams[stream], pcm)
        };
        {
            let mut state = lock(connection);
            state.results.push_back(result);
        }
        if id.options & SIGNAL != 0 && !connection.event.is_null() {
            super::own_events::signal(connection.event);
        }
    }

    if !total.is_null() {
        // SAFETY: optional out parameter.
        unsafe { total.write(commands_after) };
    }
    if let Some(t0) = t0 {
        let us = t0.elapsed().as_micros() as u64;
        if apu_diag_fast_on() {
            FAST_OPUS_CMDS.fetch_add(1, Ordering::Relaxed);
            FAST_OPUS_US.fetch_add(us, Ordering::Relaxed);
            FAST_OPUS_MAX_US.fetch_max(us, Ordering::Relaxed);
            FAST_OPUS_TID.store(current_tid(), Ordering::Relaxed);
        } else {
            let mut d = diag().lock().unwrap_or_else(|e| e.into_inner());
            d.opus_cmds += 1;
            d.opus_us += us;
            d.opus_max_us = d.opus_max_us.max(us);
            d.opus_tid = current_tid();
        }
    }
    S_OK
}

/// Decodes one packet into the command's output buffer, keeping the frames
/// from `first_frame` on, at most `frame_count` of them.
fn process(
    decoder: &mut Decoder,
    options: u32,
    command: &Process,
    pcm: &mut Vec<f32>,
    result: &mut ApuResult,
) {
    let channels = decoder.channels();
    let (input, input_length) = (command.input, command.input_length);
    let (output, output_length) = (command.output, command.output_length);
    result.input = input;
    result.input_length = input_length;
    result.output = output;
    if input.is_null() || output.is_null() || input_length == 0 {
        result.error = E_INVALIDARG;
        return;
    }
    // SAFETY: the title's packet in its connection memory.
    let packet = unsafe { std::slice::from_raw_parts(input, input_length as usize) };
    let samples = MAX_FRAMES * channels;
    if pcm.len() < samples {
        pcm.resize(samples, 0.0);
    }
    let decoded = match decoder.decode(packet, &mut pcm[..samples]) {
        Some(n) => n,
        None => {
            result.error = BAD_PACKET;
            return;
        }
    };
    // Only the prefix that this packet decoded belongs to this result.
    let first = (command.first_frame as usize).min(decoded);
    let frames = (decoded - first)
        .min(command.frame_count as usize)
        .min(output_length as usize / (4 * channels));
    if let Some(census) = census::on() {
        census.packet(command.id.stream, packet, channels, &pcm[..decoded * channels], frames);
    }
    let kept = &pcm[first * channels..(first + frames) * channels];
    let bytes = frames * channels * 4;
    if bytes > 0 {
        // SAFETY: `output` is non-null and holds at least `bytes <= output_length` bytes;
        // writing raw bytes avoids requiring 4-byte alignment on the title's `*mut u8`.
        let out = unsafe { std::slice::from_raw_parts_mut(output, bytes) };
        if options & DEINTERLEAVED_OUTPUT != 0 && channels == 2 {
            let (left, right) = out.split_at_mut(frames * 4);
            let (left, _) = left.as_chunks_mut::<4>();
            let (right, _) = right.as_chunks_mut::<4>();
            for (i, frame) in kept.as_chunks::<2>().0.iter().enumerate() {
                left[i] = frame[0].to_le_bytes();
                right[i] = frame[1].to_le_bytes();
            }
        } else {
            for (dst, &sample) in out.as_chunks_mut::<4>().0.iter_mut().zip(kept) {
                *dst = sample.to_le_bytes();
            }
        }
    }
    result.frames = frames as u32;
    result.output_length = bytes as u32;
}

pub extern "system" fn XApuDequeueResult(handle: *mut Connection, out: *mut ApuResult) -> HRESULT {
    if handle.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let _ours = Ours::enter();
    // SAFETY: a connection from `XApuConnect`.
    let connection = unsafe { &*handle };
    let mut state = lock(connection);
    let result = connection.rings.iter().find_map(|r| r.pop());
    let Some(result) = result.or_else(|| state.results.pop_front()) else {
        return PENDING_RESULTS;
    };
    let stream = result.id.stream as usize;
    state.queued[stream] -= 1;
    state.dequeued = state.dequeued.wrapping_add(1);
    // SAFETY: the title passes room for one result.
    unsafe { out.write_unaligned(result) };
    S_OK
}

pub extern "system" fn XApuGetResultCount(handle: *mut Connection, total: *mut u32) -> u32 {
    if handle.is_null() {
        return 0;
    }
    promote_audio_thread("apu-mixer");
    audio_watch::mixer_block();
    let _ours = Ours::enter();
    if audio_diag_on() {
        let tid = current_tid();
        if apu_diag_fast_on() {
            fast_record_poll(tid);
        } else {
            let now = Instant::now();
            let mut d = diag().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(prev) = d.last_poll {
                let gap_us = now.duration_since(prev).as_micros() as u64;
                d.gap_max_us = d.gap_max_us.max(gap_us);
                if gap_us > 6_000 {
                    d.over_6ms += 1;
                }
                if gap_us > 10_000 {
                    d.over_10ms += 1;
                }
            }
            d.last_poll = Some(now);
            d.polls += 1;
            let span = now.duration_since(d.window_start).as_secs_f64();
            if span >= 2.5 {
                let cpu_now = current_thread_cpu_100ns();
                let cpu_ms = cpu_now.saturating_sub(d.last_cpu_100ns) as f64 / 10_000.0;
                d.last_cpu_100ns = cpu_now;
                let cpu_pct = cpu_ms / (span * 10.0);
                let dsp_cmds = DSP_DIAG_CMDS.swap(0, Ordering::Relaxed);
                let dsp_us = DSP_DIAG_US.swap(0, Ordering::Relaxed);
                let dsp_max_us = DSP_DIAG_MAX_US.swap(0, Ordering::Relaxed);
                let (qfull, qfull_total) = take_qfull_diag(&mut d.last_qfull_total);
                tracing::info!(
                    span_s = format_args!("{span:.2}"),
                    mixer_hz = format_args!("{:.1}", d.polls as f64 / span),
                    polls = d.polls,
                    cpu_ms = format_args!("{cpu_ms:.0}"),
                    cpu_pct = format_args!("{cpu_pct:.1}%"),
                    mixer_tid = tid,
                    opus_tid = d.opus_tid,
                    gap_max_ms = format_args!("{:.2}", d.gap_max_us as f64 / 1000.0),
                    over6 = d.over_6ms,
                    over10 = d.over_10ms,
                    opus_cmds = d.opus_cmds,
                    opus_ms = format_args!("{:.1}", d.opus_us as f64 / 1000.0),
                    opus_max_ms = format_args!("{:.2}", d.opus_max_us as f64 / 1000.0),
                    dsp_cmds,
                    dsp_ms = format_args!("{:.1}", dsp_us as f64 / 1000.0),
                    dsp_max_ms = format_args!("{:.2}", dsp_max_us as f64 / 1000.0),
                    qfull,
                    qfull_total,
                    "audio diag"
                );
                d.window_start = now;
                d.polls = 0;
                d.gap_max_us = 0;
                d.over_6ms = 0;
                d.over_10ms = 0;
                d.opus_cmds = 0;
                d.opus_us = 0;
                d.opus_max_us = 0;
            }
        }
    }
    // SAFETY: a connection from `XApuConnect`.
    let connection = unsafe { &*handle };
    let state = lock(connection);
    if !total.is_null() {
        // SAFETY: optional out parameter.
        unsafe { total.write(state.dequeued) };
    }
    let waiting: usize = connection.rings.iter().map(|r| r.len()).sum();
    (waiting + state.results.len()) as u32
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "apu",
        dlls: &["xapu.dll"],
        exports: vec![
            hle_export!(XApuConnect),
            hle_export!(XApuDisconnect),
            hle_export!(XApuEnqueueCommand),
            hle_export!(XApuDequeueResult),
            hle_export!(XApuGetResultCount),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opus_pure::{Application, OpusEncoder};

    static QFULL_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn id(kind: u32, stream: u32) -> CommandId {
        CommandId {
            kind,
            stream,
            sequence: 7,
            options: 0,
            context: 0x1234,
        }
    }

    fn wait_for_results(handle: *mut Connection, expected: u32) -> u32 {
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let n = XApuGetResultCount(handle, std::ptr::null_mut());
            if n >= expected || Instant::now() >= deadline {
                return n;
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    fn dequeue_blocking(handle: *mut Connection) -> ApuResult {
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        let mut res = std::mem::MaybeUninit::<ApuResult>::zeroed();
        loop {
            let hr = XApuDequeueResult(handle, res.as_mut_ptr());
            if hr == S_OK {
                // SAFETY: written by `XApuDequeueResult` on `S_OK`.
                return unsafe { res.assume_init() };
            }
            assert_eq!(hr, PENDING_RESULTS);
            assert!(Instant::now() < deadline, "timed out waiting for XApuDequeueResult");
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    #[test]
    fn decodes_opus_as_the_title_drives_it() {
        let _qfull_guard = QFULL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(size_of::<ApuResult>(), 0x50);
        // 256 mono/stereo streams, two commands each, as the title connects.
        let input = ConnectInput {
            process: DECODE_OPUS,
            streams: 256,
            commands_per_stream: 2,
            memory: 0x10_4000,
            frames_per_output: 0,
            options: 1,
        };
        let mut output = ConnectOutput {
            memory: std::ptr::null_mut(),
            result_event: std::ptr::null_mut(),
        };
        let mut handle = std::ptr::null_mut();
        assert_eq!(XApuConnect(&input, &mut output, &mut handle), S_OK);
        let base = output.memory.cast::<u8>();

        let activate = Activate {
            id: id(ACTIVATE, 3),
            channels: 2,
            init_length: 0,
            init: std::ptr::null(),
            start_pitch: 1.0,
            processing_length: 0,
            processing: std::ptr::null_mut(),
        };
        assert_eq!(
            XApuEnqueueCommand(handle, (&raw const activate).cast(), std::ptr::null_mut()),
            S_OK
        );

        // A 20 ms stereo packet of a 440 Hz tone.
        let tone: Vec<f32> = (0..960 * 2)
            .map(|i| ((i / 2) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
            .collect();
        let mut encoder = OpusEncoder::new(48_000, 2, Application::Audio).unwrap();
        let mut packet = [0u8; 1500];
        let n = encoder.encode(&tone, 960, &mut packet).unwrap();
        // SAFETY: inside the connection memory.
        unsafe { std::ptr::copy_nonoverlapping(packet.as_ptr(), base, n) };
        let process = Process {
            id: id(PROCESS, 3),
            pitch_ramp: 0.0,
            target_pitch: 1.0,
            first_frame: 0,
            frame_count: 960,
            input_length: n as u32,
            input: base,
            output_length: 0xf00 * 2,
            output: base.wrapping_add(0x14000),
        };
        let mut total = 0;
        assert_eq!(
            XApuEnqueueCommand(handle, (&raw const process).cast(), &mut total),
            S_OK
        );
        assert_eq!(total, 2);
        // Two results queued for stream 3: its queue is full.
        assert_eq!(
            XApuEnqueueCommand(handle, (&raw const process).cast(), &mut total),
            QUEUE_FULL
        );
        assert_eq!(wait_for_results(handle, 2), 2);

        let first = dequeue_blocking(handle);
        let (kind, error, context) = (first.id.kind, first.error, first.id.context);
        assert_eq!((kind, error, context), (ACTIVATE, S_OK, 0x1234));
        let decoded = dequeue_blocking(handle);
        let (kind, error, frames, length) = (
            decoded.id.kind,
            decoded.error,
            decoded.frames,
            decoded.output_length,
        );
        assert_eq!((kind, error, frames, length), (PROCESS, S_OK, 960, 960 * 8));
        // SAFETY: the decoder wrote 960 stereo frames there.
        let pcm =
            unsafe { std::slice::from_raw_parts(base.wrapping_add(0x14000).cast::<f32>(), 1920) };
        let energy: f32 = pcm.iter().map(|s| s * s).sum::<f32>() / 1920.0;
        assert!(energy > 0.01, "decoded a tone, energy {energy}");
        let mut result = std::mem::MaybeUninit::<ApuResult>::zeroed();
        assert_eq!(
            XApuDequeueResult(handle, result.as_mut_ptr()),
            PENDING_RESULTS
        );
        let mut dequeued = 0;
        assert_eq!(XApuGetResultCount(handle, &mut dequeued), 0);
        assert_eq!(dequeued, 2);

        // A process on a stream that was never activated fails in its result.
        let mut stray = process;
        stray.id.stream = 4;
        assert_eq!(
            XApuEnqueueCommand(handle, (&raw const stray).cast(), &mut total),
            S_OK
        );
        let error = dequeue_blocking(handle).error;
        assert_eq!(error, INVALID_STREAM);
        assert_eq!(XApuDisconnect(handle), S_OK);
    }

    #[test]
    #[ignore = "times production XApu commands with a synthetic Opus packet"]
    fn benchmark_opus_commands() {
        const ROUNDS: usize = 512;
        const WARMUP: usize = 64;
        const FRAMES: usize = 960;
        let tone: Vec<f32> = (0..FRAMES * 2)
            .map(|i| ((i / 2) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
            .collect();
        let mut encoder = OpusEncoder::new(48_000, 2, Application::Audio).unwrap();
        let mut packet = [0; 1500];
        let n = encoder.encode(&tone, FRAMES, &mut packet).unwrap();
        let mut reference = OpusDecoder::new(48_000, 2).unwrap();
        let mut expected = vec![0.; MAX_FRAMES * 2];
        for _ in 0..WARMUP + ROUNDS {
            assert_eq!(
                reference
                    .decode(&packet[..n], MAX_FRAMES, &mut expected)
                    .unwrap(),
                FRAMES
            );
        }
        let expected: Vec<_> = expected[..FRAMES * 2]
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();

        for sample in 0..=7 {
            let input = ConnectInput {
                process: DECODE_OPUS,
                streams: 1,
                commands_per_stream: 1,
                memory: 64 << 10,
                frames_per_output: 0,
                options: 0,
            };
            let mut output = ConnectOutput {
                memory: std::ptr::null_mut(),
                result_event: std::ptr::null_mut(),
            };
            let mut handle = std::ptr::null_mut();
            assert_eq!(XApuConnect(&input, &mut output, &mut handle), S_OK);
            let base = output.memory.cast::<u8>();
            // SAFETY: packet fits before the output range in connection memory.
            unsafe { std::ptr::copy_nonoverlapping(packet.as_ptr(), base, n) };
            let call = |command| {
                assert_eq!(
                    XApuEnqueueCommand(handle, command, std::ptr::null_mut()),
                    S_OK
                );
                dequeue_blocking(handle)
            };
            let activate = Activate {
                id: id(ACTIVATE, 0),
                channels: 2,
                init_length: 0,
                init: std::ptr::null(),
                start_pitch: 1.0,
                processing_length: 0,
                processing: std::ptr::null_mut(),
            };
            assert_eq!({ call((&raw const activate).cast()).error }, S_OK);
            let address = base.wrapping_add(2048);
            let request = Process {
                id: id(PROCESS, 0),
                pitch_ramp: 0.0,
                target_pitch: 1.0,
                first_frame: 0,
                frame_count: FRAMES as u32,
                input_length: n as u32,
                input: base,
                output_length: (FRAMES * 8) as u32,
                output: address,
            };
            let run = |rounds| {
                for _ in 0..rounds {
                    let done = call((&raw const request).cast());
                    assert_eq!((done.error, done.frames), (S_OK, FRAMES as u32));
                }
            };
            run(WARMUP);
            let start = std::time::Instant::now();
            run(ROUNDS);
            let elapsed = start.elapsed();
            // SAFETY: the last command wrote this range in connection memory.
            let pcm = unsafe { std::slice::from_raw_parts(address, FRAMES * 8) };
            assert_eq!(pcm, expected);
            assert_eq!(XApuDisconnect(handle), S_OK);
            if sample != 0 {
                eprintln!(
                    "opus-command sample={sample} decodes={ROUNDS} wall_ns={}",
                    elapsed.as_nanos()
                );
            }
        }
    }

    #[test]
    fn decodes_into_unaligned_output_interleaved_and_deinterleaved() {
        let tone: Vec<f32> = (0..960 * 2)
            .map(|i| {
                let phase = (i / 2) as f32 * std::f32::consts::TAU / 48_000.0;
                if i % 2 == 0 {
                    (phase * 440.0).sin() * 0.5
                } else {
                    (phase * 880.0).sin() * 0.25
                }
            })
            .collect();
        let mut encoder = OpusEncoder::new(48_000, 2, Application::Audio).unwrap();
        let mut packet = [0u8; 1500];
        let n = encoder.encode(&tone, 960, &mut packet).unwrap();

        for (options, deinterleaved) in [(0u32, false), (DEINTERLEAVED_OUTPUT, true)] {
            let input = ConnectInput {
                process: DECODE_OPUS,
                streams: 4,
                commands_per_stream: 4,
                memory: 0x4_0000,
                frames_per_output: 0,
                options,
            };
            let mut output = ConnectOutput {
                memory: std::ptr::null_mut(),
                result_event: std::ptr::null_mut(),
            };
            let mut handle = std::ptr::null_mut();
            assert_eq!(XApuConnect(&input, &mut output, &mut handle), S_OK);
            let base = output.memory.cast::<u8>();

            // Invalid channel counts fail cleanly without activating the stream.
            for bad_channels in [0u32, 3, u32::MAX] {
                let bad = Activate {
                    id: id(ACTIVATE, 0),
                    channels: bad_channels,
                    init_length: 0,
                    init: std::ptr::null(),
                    start_pitch: 1.0,
                    processing_length: 0,
                    processing: std::ptr::null_mut(),
                };
                assert_eq!(
                    XApuEnqueueCommand(handle, (&raw const bad).cast(), std::ptr::null_mut()),
                    S_OK
                );
                let err = dequeue_blocking(handle).error;
                assert_eq!(err, E_INVALIDARG, "channels={bad_channels}");
            }

            // Activate two identical stereo decoders so aligned and unaligned outputs match bit-for-bit.
            for stream in [0u32, 1] {
                let activate = Activate {
                    id: id(ACTIVATE, stream),
                    channels: 2,
                    init_length: 0,
                    init: std::ptr::null(),
                    start_pitch: 1.0,
                    processing_length: 0,
                    processing: std::ptr::null_mut(),
                };
                assert_eq!(
                    XApuEnqueueCommand(handle, (&raw const activate).cast(), std::ptr::null_mut()),
                    S_OK
                );
                let err = dequeue_blocking(handle).error;
                assert_eq!(err, S_OK);
            }

            // SAFETY: inside the connection memory.
            unsafe { std::ptr::copy_nonoverlapping(packet.as_ptr(), base, n) };
            let aligned_out = base.wrapping_add(0x10000);
            let unaligned_out = base.wrapping_add(0x20001); // 1 mod 4: misaligned for f32

            for (stream, out_ptr, frame_count) in [
                (0u32, aligned_out, 960u32),
                (1u32, unaligned_out, 960u32),
                (1u32, base.wrapping_add(0x30003), 0u32), // zero frames at misaligned ptr
            ] {
                let proc_cmd = Process {
                    id: id(PROCESS, stream),
                    pitch_ramp: 0.0,
                    target_pitch: 1.0,
                    first_frame: 0,
                    frame_count,
                    input_length: n as u32,
                    input: base,
                    output_length: 960 * 8,
                    output: out_ptr,
                };
                assert_eq!(
                    XApuEnqueueCommand(handle, (&raw const proc_cmd).cast(), std::ptr::null_mut()),
                    S_OK
                );
                let decoded = dequeue_blocking(handle);
                let (err, frames, len) = (decoded.error, decoded.frames, decoded.output_length);
                assert_eq!((err, frames, len), (S_OK, frame_count, frame_count * 8));
            }

            // SAFETY: both output regions are inside connection memory and hold 960 * 8 bytes.
            let (aligned_bytes, unaligned_bytes) = unsafe {
                (
                    std::slice::from_raw_parts(aligned_out, 960 * 8),
                    std::slice::from_raw_parts(unaligned_out, 960 * 8),
                )
            };
            assert_eq!(
                unaligned_bytes, aligned_bytes,
                "unaligned output must match aligned output (deinterleaved={deinterleaved})"
            );
            let samples: Vec<f32> = unaligned_bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect();
            let energy: f32 = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
            assert!(
                energy > 0.01,
                "expected decoded tone (deinterleaved={deinterleaved}), energy={energy}"
            );
            // Switch from the warmed stereo scratch to a mono decoder and crop
            // to an unaligned output. Compare against a fresh decoder and check
            // that neither stale stereo samples nor a partial f32 escape.
            let mono = Activate {
                id: id(ACTIVATE, 2),
                channels: 1,
                init_length: 0,
                init: std::ptr::null(),
                start_pitch: 1.0,
                processing_length: 0,
                processing: std::ptr::null_mut(),
            };
            let submit = |command| {
                assert_eq!(
                    XApuEnqueueCommand(handle, command, std::ptr::null_mut()),
                    S_OK
                );
                dequeue_blocking(handle)
            };
            assert_eq!({ submit((&raw const mono).cast()).error }, S_OK);

            let mut expected = vec![0.0; MAX_FRAMES];
            let mut reference = OpusDecoder::new(48_000, 1).unwrap();
            let frames = reference
                .decode(&packet[..n], MAX_FRAMES, &mut expected)
                .unwrap();
            assert_eq!(frames, 960);
            let crop = base.wrapping_add(0x30003);
            // SAFETY: the crop output and its guard fit in the connection.
            unsafe { crop.write_bytes(0xa5, 18) };
            let command = Process {
                id: id(PROCESS, 2),
                pitch_ramp: 0.0,
                target_pitch: 1.0,
                first_frame: 917,
                frame_count: 8,
                input_length: n as u32,
                input: base,
                output_length: 17,
                output: crop,
            };
            let invalid = base.wrapping_add(0x1000);
            // SAFETY: this byte is in unused connection memory. Its packet
            // mode requires a frame count byte that the packet omits.
            unsafe { invalid.write(0xff) };
            let bad = Process {
                input: invalid,
                input_length: 1,
                ..command
            };
            let failed = submit((&raw const bad).cast());
            assert_eq!(
                (failed.error, failed.frames, failed.output_length),
                (BAD_PACKET, 0, 0)
            );
            // SAFETY: the guarded output is still inside the connection.
            assert_eq!(unsafe { std::slice::from_raw_parts(crop, 18) }, [0xa5; 18]);

            let got = submit((&raw const command).cast());
            assert_eq!((got.error, got.frames, got.output_length), (S_OK, 4, 16));
            // SAFETY: all 18 bytes remain inside connection memory.
            let crop = unsafe { std::slice::from_raw_parts(crop, 18) };
            let wanted: Vec<_> = expected[917..921]
                .iter()
                .flat_map(|sample| sample.to_le_bytes())
                .collect();
            assert_eq!(&crop[..16], wanted);
            assert_eq!(&crop[16..], [0xa5, 0xa5]);
            assert_eq!(XApuDisconnect(handle), S_OK);
        }
    }

    #[test]
    fn decodes_opus_asynchronously_on_worker_pool() {
        let mut encoder = OpusEncoder::new(48_000, 1, Application::Audio).unwrap();
        let pcm: Vec<f32> = (0..960)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
            .collect();
        let mut packet = [0u8; 512];
        let mut n = 0;
        for _ in 0..3 {
            n = encoder.encode(&pcm, 960, &mut packet).unwrap();
        }
        assert!(n > 0);

        let streams = 16usize;
        let memory_len = 0x8_0000usize;
        let layout = Layout::from_size_align(memory_len, 16).unwrap();
        // SAFETY: non-zero layout.
        let memory = unsafe { std::alloc::alloc_zeroed(layout) };
        assert!(!memory.is_null());
        let state = Arc::new(Mutex::new(State {
            stream_count: streams,
            queued: vec![0; streams],
            results: VecDeque::new(),
            commands: 0,
            dequeued: 0,
        }));
        let rings = result_rings(4, streams, 4);
        let (workers, worker_threads) = spawn_workers(4, streams, 0, 0, &state, &rings);
        let handle = Box::into_raw(Box::new(Connection {
            memory,
            layout,
            event: std::ptr::null_mut(),
            options: 0,
            per_stream: 4,
            state,
            sync: Mutex::new(SyncDecoders {
                streams: Vec::new(),
                pcm: Vec::new(),
            }),
            workers,
            worker_threads,
            rings,
        }));

        // SAFETY: inside `memory`.
        unsafe { std::ptr::copy_nonoverlapping(packet.as_ptr(), memory, n) };
        for s in 0..8u32 {
            let activate = Activate {
                id: id(ACTIVATE, s),
                channels: 1,
                init_length: 0,
                init: std::ptr::null(),
                start_pitch: 1.0,
                processing_length: 0,
                processing: std::ptr::null_mut(),
            };
            assert_eq!(
                XApuEnqueueCommand(handle, (&raw const activate).cast(), std::ptr::null_mut()),
                S_OK
            );
            let proc_cmd = Process {
                id: id(PROCESS, s),
                pitch_ramp: 0.0,
                target_pitch: 1.0,
                first_frame: 0,
                frame_count: 960,
                input_length: n as u32,
                input: memory,
                output_length: 960 * 4,
                output: memory.wrapping_add(0x1000 + s as usize * 0x2000),
            };
            assert_eq!(
                XApuEnqueueCommand(handle, (&raw const proc_cmd).cast(), std::ptr::null_mut()),
                S_OK
            );
        }

        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        let mut received = 0usize;
        let mut decoded_ok = 0usize;
        while received < 16 && Instant::now() < deadline {
            let mut res = std::mem::MaybeUninit::<ApuResult>::zeroed();
            if XApuDequeueResult(handle, res.as_mut_ptr()) == S_OK {
                // SAFETY: initialized by `XApuDequeueResult`.
                let r = unsafe { res.assume_init() };
                let (err, kind, frames) = (r.error, r.id.kind, r.frames);
                assert_eq!(err, S_OK);
                if kind == PROCESS {
                    assert_eq!(frames, 960);
                    decoded_ok += 1;
                }
                received += 1;
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        assert_eq!((received, decoded_ok), (16, 8));
        assert_eq!(XApuDisconnect(handle), S_OK);
    }

    #[test]
    fn queue_full_increments_diag_counter() {
        let _qfull_guard = QFULL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = APU_QUEUE_FULL_TOTAL.load(Ordering::Relaxed);
        let mut last_total = before;

        let input = ConnectInput {
            process: DECODE_OPUS,
            streams: 2,
            commands_per_stream: 2,
            memory: 0x4000,
            frames_per_output: 0,
            options: 0,
        };
        let mut output = ConnectOutput {
            memory: std::ptr::null_mut(),
            result_event: std::ptr::null_mut(),
        };
        let mut handle = std::ptr::null_mut();
        assert_eq!(XApuConnect(&input, &mut output, &mut handle), S_OK);

        let notify = id(NOTIFY, 0);
        assert_eq!(XApuEnqueueCommand(handle, &notify, std::ptr::null_mut()), S_OK);
        assert_eq!(XApuEnqueueCommand(handle, &notify, std::ptr::null_mut()), S_OK);
        assert_eq!(APU_QUEUE_FULL_TOTAL.load(Ordering::Relaxed), before);

        // Other error paths must not increment the QUEUE_FULL counter.
        let bad_stream = id(NOTIFY, 99);
        assert_eq!(
            XApuEnqueueCommand(handle, &bad_stream, std::ptr::null_mut()),
            INVALID_STREAM
        );
        let bad_kind = id(99, 0);
        assert_eq!(
            XApuEnqueueCommand(handle, &bad_kind, std::ptr::null_mut()),
            INVALID_COMMAND
        );
        assert_eq!(APU_QUEUE_FULL_TOTAL.load(Ordering::Relaxed), before);

        // Three consecutive QUEUE_FULL returns increment total and window delta by 3.
        for _ in 0..3 {
            assert_eq!(
                XApuEnqueueCommand(handle, &notify, std::ptr::null_mut()),
                QUEUE_FULL
            );
        }
        assert_eq!(APU_QUEUE_FULL_TOTAL.load(Ordering::Relaxed), before + 3);
        assert_eq!(take_qfull_diag(&mut last_total), (3, before + 3));
        // Quiet follow-up window reports delta=0 while preserving total.
        assert_eq!(take_qfull_diag(&mut last_total), (0, before + 3));

        // Dequeue one slot, enqueue S_OK (no increment), then trigger 2 more QUEUE_FULL.
        let _ = dequeue_blocking(handle);
        assert_eq!(XApuEnqueueCommand(handle, &notify, std::ptr::null_mut()), S_OK);
        assert_eq!(APU_QUEUE_FULL_TOTAL.load(Ordering::Relaxed), before + 3);
        for _ in 0..2 {
            assert_eq!(
                XApuEnqueueCommand(handle, &notify, std::ptr::null_mut()),
                QUEUE_FULL
            );
        }
        assert_eq!(take_qfull_diag(&mut last_total), (2, before + 5));
        assert_eq!(XApuDisconnect(handle), S_OK);
    }

    /// mac: `WINMAC_APU_FAST=check` gives out what the plain decoder does,
    /// finds the other one's samples the same, and notices when they are not.
    #[test]
    fn both_decoders_check_each_other() {
        let mut encoder = OpusEncoder::new(48_000, 2, Application::Audio).unwrap();
        let plain = || OpusDecoder::new(48_000, 2).unwrap();
        let fast = Decoder::Fast(crate::kerne::OpusDecoder::new(48_000, 2).unwrap());
        let (mut alone, mut both) = (plain(), Decoder::Both(plain(), Box::new(fast), Vec::new()));
        let (mut a, mut b) = (vec![0f32; MAX_FRAMES * 2], vec![0f32; MAX_FRAMES * 2]);
        let before = check::OPUS.so_far();
        for i in 0..12 {
            let sound: Vec<f32> =
                (0..960 * 2).map(|n| ((n / 2 + i * 960) as f32 * [0.021, 0.034][n % 2]).sin() * 0.5).collect();
            let mut packet = vec![0u8; 1500];
            let length = encoder.encode(&sound, 960, &mut packet).unwrap();
            if i == 11
                && let Decoder::Both(_, fast, _) = &mut both
            {
                fast.reset();
            }
            let decoded = both.decode(&packet[..length], &mut b);
            assert_eq!(decoded, alone.decode(&packet[..length], MAX_FRAMES, &mut a).ok());
            assert_eq!(decoded, Some(960));
            assert!(check::same(&a, &b), "packet {i}");
        }
        let after = check::OPUS.so_far();
        assert_eq!((after.0 - before.0, after.1 - before.1), (12, 1));
    }

    #[test]
    fn helpers_are_raised_only_when_asked() {
        for off in [None, Some(""), Some("0"), Some("10"), Some("16"), Some("high")] {
            assert_eq!(parse_helper_priority(off), None, "{off:?}");
        }
        assert_eq!(parse_helper_priority(Some("1")), Some(11));
        assert_eq!(parse_helper_priority(Some(" 13 ")), Some(13));
        assert_eq!(parse_helper_priority(Some("15")), Some(15));
    }

    /// Everything a worker writes comes out once and in order, with the ring
    /// going round many times and either side ahead of the other at times.
    #[test]
    fn a_result_ring_keeps_every_result_in_order() {
        const RESULTS: u32 = 200_000;
        let ring = Arc::new(ResultRing::new(6));
        assert!(ring.pop().is_none() && ring.len() == 0);
        let worker = std::thread::spawn({
            let ring = Arc::clone(&ring);
            move || {
                for sequence in 0..RESULTS {
                    // SAFETY: plain numbers and null pointers.
                    let mut result: ApuResult = unsafe { std::mem::zeroed() };
                    result.id.sequence = sequence;
                    result.usec = u64::from(sequence) << 20;
                    ring.push(result);
                }
            }
        });
        for want in 0..RESULTS {
            let result = loop {
                assert!(ring.len() <= 6);
                if let Some(result) = ring.pop() {
                    break result;
                }
                std::hint::spin_loop();
            };
            let (sequence, usec) = (result.id.sequence, result.usec);
            assert_eq!((sequence, usec), (want, u64::from(want) << 20));
        }
        worker.join().unwrap();
        assert!(ring.pop().is_none());
    }

    #[test]
    fn async_worker_count_defaults_to_four_unless_zero() {
        assert_eq!(parse_async_worker_count(None, None), 4);
        assert_eq!(parse_async_worker_count(Some(""), None), 4);
        assert_eq!(parse_async_worker_count(Some("1"), None), 4);
        assert_eq!(parse_async_worker_count(Some("0"), None), 0);
        assert_eq!(parse_async_worker_count(Some(" 0 "), Some("6")), 0);
        assert_eq!(parse_async_worker_count(None, Some("6")), 6);
        assert_eq!(parse_async_worker_count(None, Some(" 16 ")), 8);
        assert_eq!(parse_async_worker_count(None, Some("0")), 0);
        assert_eq!(parse_async_worker_count(None, Some("invalid")), 4);

        if std::env::var_os("WINMAC_APU_ASYNC").is_none()
            && std::env::var_os("WINMAC_APU_WORKERS").is_none()
        {
            assert_eq!(async_worker_count(), 4);
            let input = ConnectInput {
                process: DECODE_OPUS,
                streams: 4,
                commands_per_stream: 2,
                memory: 0x4000,
                frames_per_output: 0,
                options: 0,
            };
            let mut output = ConnectOutput {
                memory: std::ptr::null_mut(),
                result_event: std::ptr::null_mut(),
            };
            let mut handle = std::ptr::null_mut();
            assert_eq!(XApuConnect(&input, &mut output, &mut handle), S_OK);
            // SAFETY: valid connection handle from `XApuConnect`.
            assert_eq!(unsafe { (*handle).workers.len() }, 4);
            assert_eq!(XApuDisconnect(handle), S_OK);
        }
    }
}
