//! mac: the title's queues on Metal (`WINMAC_GPU=metal`).
//!
//! What the title submits is held per queue in order, behind the memory
//! values its segments wait for (`crate::hold`, as on the D3D12 path).
//! What may run is submitted to the one Metal queue at once, a command
//! buffer per segment, with no CPU wait: the title's work runs while it
//! records the next. Each submission owes, once the GPU has run it, its
//! segments' bottom-of-pipe writes and query values, and the fence Signals
//! queued behind it; a thread of ours waits for each serial in turn and pays
//! what it owes, then runs what that let run ([`completion`]). Every
//! submission goes to the same Metal queue, so a serial is run after every
//! smaller one: a Signal behind anything submitted is owed at the last
//! serial submitted.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use crate::hold::{Held, Item, World};
use crate::list::metal::Segment;
use crate::object::This;
use crate::queue::Written;

use super::submit_trace::{self, Stage};

/// What a serial owes once the GPU has run it.
#[derive(Default)]
struct Owed {
    serial: u64,
    writes: Vec<(u64, Written, usize)>,
    signals: Vec<(usize, u64)>,
    /// IDs in [`PENDING`] cleared once `pay` has written `writes` and `signals`.
    pending_ids: Vec<u64>,
    /// The segments, kept until then (their streams' argument bytes and
    /// textures).
    segments: Vec<Arc<Segment>>,
    /// Wraps resolved anew at submission time, pinned until the GPU finishes.
    pins: super::memory::Pins,
    /// Staging memory of texture uploads.
    staging: Vec<super::texture::Staging>,
    /// The GPU ended it in an error (`WINMAC_M4_ERHOLUNG`): what it was to write may be missing.
    lost: bool,
    /// How often what it brings to the card was brought already, and lost (`super::once`).
    tries: u32,
    /// For the log then: how often its words were widened (`given::widened_here`), and what they asked for.
    widened: [u32; 2],
    wanted: Option<super::given::Wanted>,
}

/// Bottom-of-pipe writes and fence signals already submitted to Metal's single
/// FIFO command queue but not yet paid to CPU memory / `crate::fence`.
/// Visible only to `pump()`'s GPU-to-GPU dependency checks so dependent work
/// streams onto the GPU without waiting for a CPU completion round-trip.
struct PendingEntry {
    id: u64,
    writes: Vec<(u64, Written, usize)>,
    signals: Vec<(usize, u64)>,
}

static NEXT_PENDING_ID: AtomicU64 = AtomicU64::new(1);
static PENDING: Mutex<VecDeque<PendingEntry>> = Mutex::new(VecDeque::new());

fn record_pending(writes: Vec<(u64, Written, usize)>, signals: Vec<(usize, u64)>) -> u64 {
    let id = NEXT_PENDING_ID.fetch_add(1, Ordering::Relaxed);
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push_back(PendingEntry { id, writes, signals });
    id
}

fn finish_pending(ids: &[u64]) {
    if ids.is_empty() {
        return;
    }
    let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    p.retain(|e| !ids.contains(&e.id));
}

fn pending_leaves_check(wait: &crate::hold::ValueWait) -> Option<Option<bool>> {
    let p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    for e in p.iter().rev() {
        if let Some(&(at, what, bytes)) = e.writes.iter().rev().find(|&&(at, _, n)| wait.reads(at, n as u64)) {
            return Some(match what {
                Written::Value(v) if at == wait.address && bytes >= usize::from(wait.bytes) => wait.holds_for(v),
                _ => None,
            });
        }
    }
    None
}

fn pending_fence_value(f: usize) -> u64 {
    let mut v = crate::fence::value(f as This);
    let p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    for e in p.iter() {
        for &(pf, pv) in &e.signals {
            if pf == f && pv > v {
                v = pv;
            }
        }
    }
    v
}

struct State {
    /// The frame whose viewed textures were brought up to date.
    refreshed: u64,
    held: Held<Arc<Segment>>,
}

/// Jobs handed from `execute` / `pump` / `upload_viewed` / `signal` to the
/// dedicated Metal submit worker in strict FIFO submission order.
enum SubmitJob {
    Batch {
        seq: u64,
        words: Vec<u64>,
        keep_bytes: Vec<Vec<u128>>,
        owed: Owed,
    },
    Uploads {
        seq: u64,
        stream: super::Stream,
        staging: Vec<super::texture::Staging>,
    },
    Signal {
        fence: usize,
        value: u64,
        pending_id: u64,
    },
    Present {
        frame: u64,
        size: Option<(u32, u32)>,
        texture: Option<Arc<super::texture::MetalTexture>>,
        overlay: Option<Arc<super::texture::MetalTexture>>,
        marks: u64,
    },
    Sync(Arc<(Mutex<bool>, Condvar)>),
}

impl SubmitJob {
    /// For `WINMAC_SUBMIT_TRACE`: its kind, what tells it apart, and its words.
    fn told(&self) -> (u8, u64, u64) {
        match self {
            SubmitJob::Batch { seq, words, .. } => (0, *seq, words.len() as u64),
            SubmitJob::Uploads { seq, .. } => (1, *seq, 0),
            SubmitJob::Signal { pending_id, .. } => (2, *pending_id, 0),
            SubmitJob::Present { frame, .. } => (3, *frame, 0),
            SubmitJob::Sync(_) => (4, 0, 0),
        }
    }
}

struct QueuedSubmit {
    enq_ns: u64,
    job: SubmitJob,
}

fn submit_diag_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_SUBMIT_DIAG");
        if on {
            tracing::info!("WINMAC_METAL_SUBMIT_DIAG=1: tracking submit thread idle/busy and queue backlog");
        }
        on
    })
}

fn present_wait_diag_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_PRESENT_WAIT_DIAG");
        if on {
            tracing::info!("WINMAC_METAL_PRESENT_WAIT_DIAG=1: tracking present() backpressure and flush_submits() waits");
        }
        on
    })
}

fn exec_diag_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_EXEC_DIAG");
        if on {
            tracing::info!("WINMAC_METAL_EXEC_DIAG=1: tracking execute() phases and STATE mutex wait times");
        }
        on
    })
}

fn diag_now_ns() -> u64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
}

/// For how long a job that joined the queue at `joined` has stood in it, in ns; 0 where nobody noted that.
fn stood(joined: u64) -> u64 {
    if joined == 0 { 0 } else { diag_now_ns().saturating_sub(joined) }
}

struct SubmitDiag {
    enq_jobs: AtomicU64,
    enq_nonempty: AtomicU64,
    enq_max_depth: AtomicU64,
    enq_depth_sum: AtomicU64,
    idle_waits: AtomicU64,
    idle_ns: AtomicU64,
    idle_max_ns: AtomicU64,
    late_wait_ns: AtomicU64,
    pop_jobs: AtomicU64,
    pop_backlog_hits: AtomicU64,
    pop_max_depth: AtomicU64,
    coalesced_uploads: AtomicU64,
    coalesced_batches: AtomicU64,
    qlat_ns: AtomicU64,
    qlat_max_ns: AtomicU64,
    busy_ns: AtomicU64,
    busy_batch_ns: AtomicU64,
    busy_uploads_ns: AtomicU64,
    busy_signal_ns: AtomicU64,
    busy_present_ns: AtomicU64,
    busy_sync_ns: AtomicU64,
    batch_count: AtomicU64,
    present_count: AtomicU64,
    sync_count: AtomicU64,
}

static SUBMIT_DIAG: SubmitDiag = SubmitDiag {
    enq_jobs: AtomicU64::new(0),
    enq_nonempty: AtomicU64::new(0),
    enq_max_depth: AtomicU64::new(0),
    enq_depth_sum: AtomicU64::new(0),
    idle_waits: AtomicU64::new(0),
    idle_ns: AtomicU64::new(0),
    idle_max_ns: AtomicU64::new(0),
    late_wait_ns: AtomicU64::new(0),
    pop_jobs: AtomicU64::new(0),
    pop_backlog_hits: AtomicU64::new(0),
    pop_max_depth: AtomicU64::new(0),
    coalesced_uploads: AtomicU64::new(0),
    coalesced_batches: AtomicU64::new(0),
    qlat_ns: AtomicU64::new(0),
    qlat_max_ns: AtomicU64::new(0),
    busy_ns: AtomicU64::new(0),
    busy_batch_ns: AtomicU64::new(0),
    busy_uploads_ns: AtomicU64::new(0),
    busy_signal_ns: AtomicU64::new(0),
    busy_present_ns: AtomicU64::new(0),
    busy_sync_ns: AtomicU64::new(0),
    batch_count: AtomicU64::new(0),
    present_count: AtomicU64::new(0),
    sync_count: AtomicU64::new(0),
};

#[repr(usize)]
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum FlushCaller {
    SerialForToken = 0,
    SyncPresent = 1,
    Other = 2,
}

struct PresentFlushDiag {
    async_calls: AtomicU64,
    backpressure_waits: AtomicU64,
    wait_ns: AtomicU64,
    wait_max_ns: AtomicU64,
    sync_calls: AtomicU64,
    sync_total_ns: AtomicU64,
    sync_max_ns: AtomicU64,
    flush_calls: [AtomicU64; 3],
    flush_ns: [AtomicU64; 3],
    flush_max_ns: [AtomicU64; 3],
    flush_qdepth_sum: [AtomicU64; 3],
    sft_calls: AtomicU64,
    sft_needed_flush: AtomicU64,
}

static PRESENT_DIAG: PresentFlushDiag = PresentFlushDiag {
    async_calls: AtomicU64::new(0),
    backpressure_waits: AtomicU64::new(0),
    wait_ns: AtomicU64::new(0),
    wait_max_ns: AtomicU64::new(0),
    sync_calls: AtomicU64::new(0),
    sync_total_ns: AtomicU64::new(0),
    sync_max_ns: AtomicU64::new(0),
    flush_calls: [const { AtomicU64::new(0) }; 3],
    flush_ns: [const { AtomicU64::new(0) }; 3],
    flush_max_ns: [const { AtomicU64::new(0) }; 3],
    flush_qdepth_sum: [const { AtomicU64::new(0) }; 3],
    sft_calls: AtomicU64::new(0),
    sft_needed_flush: AtomicU64::new(0),
};

#[repr(usize)]
#[derive(Clone, Copy)]
enum StateCaller {
    Execute = 0,
    PrepareUpload = 1,
    Signal = 2,
    Wait = 3,
    RunReady = 4,
    SubmitEmpty = 5,
    Completion = 6,
    Other = 7,
}

struct StateDiag {
    acquires: [AtomicU64; 8],
    contended: [AtomicU64; 8],
    wait_ns: [AtomicU64; 8],
    wait_max_ns: [AtomicU64; 8],
    try_misses: AtomicU64,
}

static STATE_DIAG: StateDiag = StateDiag {
    acquires: [const { AtomicU64::new(0) }; 8],
    contended: [const { AtomicU64::new(0) }; 8],
    wait_ns: [const { AtomicU64::new(0) }; 8],
    wait_max_ns: [const { AtomicU64::new(0) }; 8],
    try_misses: AtomicU64::new(0),
};

struct ExecDiag {
    calls: AtomicU64,
    lists_sum: AtomicU64,
    segs_sum: AtomicU64,
    total_ns: AtomicU64,
    max_ns: AtomicU64,
    drain_ns: AtomicU64,
    sync_heaps_ns: AtomicU64,
    shadow_ns: AtomicU64,
    upload_ns: AtomicU64,
    complete_ns: AtomicU64,
    state_lock_ns: AtomicU64,
    push_ns: AtomicU64,
    pump_ns: AtomicU64,
}

static EXEC_DIAG: ExecDiag = ExecDiag {
    calls: AtomicU64::new(0),
    lists_sum: AtomicU64::new(0),
    segs_sum: AtomicU64::new(0),
    total_ns: AtomicU64::new(0),
    max_ns: AtomicU64::new(0),
    drain_ns: AtomicU64::new(0),
    sync_heaps_ns: AtomicU64::new(0),
    shadow_ns: AtomicU64::new(0),
    upload_ns: AtomicU64::new(0),
    complete_ns: AtomicU64::new(0),
    state_lock_ns: AtomicU64::new(0),
    push_ns: AtomicU64::new(0),
    pump_ns: AtomicU64::new(0),
};

/// Logs 5-second CPU diagnostics for whichever of `WINMAC_METAL_SUBMIT_DIAG`,
/// `WINMAC_METAL_PRESENT_WAIT_DIAG`, `WINMAC_METAL_EXEC_DIAG` are enabled (no-op when all 0).
pub(crate) fn log_diag(frames: f64, seconds: f64) {
    let f = frames.max(1.0);
    let _ = seconds;
    if gather_most().is_some() {
        let take = |a: &AtomicU64| a.swap(0, Ordering::Relaxed);
        tracing::info!(
            "metal gather (WINMAC_METAL_GATHER), a frame: {:.2} batches waited, {:.2} joined them, {:.3} ms waited, \
             {:.2} signals rode along; ended by another job {:.2}, words {:.2}, the GPU {:.2}, time {:.2}",
            take(&GATHER_WAITS) as f64 / f,
            take(&GATHER_JOINED) as f64 / f,
            take(&GATHER_NS) as f64 / 1e6 / f,
            take(&GATHER_SIGNALS) as f64 / f,
            take(&GATHER_ENDS[0]) as f64 / f,
            take(&GATHER_ENDS[1]) as f64 / f,
            take(&GATHER_ENDS[2]) as f64 / f,
            take(&GATHER_ENDS[3]) as f64 / f,
        );
    }
    if submit_diag_on() {
        let idle_waits = SUBMIT_DIAG.idle_waits.swap(0, Ordering::Relaxed);
        let idle_ns = SUBMIT_DIAG.idle_ns.swap(0, Ordering::Relaxed);
        let idle_max_ns = SUBMIT_DIAG.idle_max_ns.swap(0, Ordering::Relaxed);
        let late_ns = SUBMIT_DIAG.late_wait_ns.swap(0, Ordering::Relaxed);
        let busy_ns = SUBMIT_DIAG.busy_ns.swap(0, Ordering::Relaxed);
        let busy_batch_ns = SUBMIT_DIAG.busy_batch_ns.swap(0, Ordering::Relaxed);
        let busy_up_ns = SUBMIT_DIAG.busy_uploads_ns.swap(0, Ordering::Relaxed);
        let busy_sig_ns = SUBMIT_DIAG.busy_signal_ns.swap(0, Ordering::Relaxed);
        let busy_pres_ns = SUBMIT_DIAG.busy_present_ns.swap(0, Ordering::Relaxed);
        let busy_sync_ns = SUBMIT_DIAG.busy_sync_ns.swap(0, Ordering::Relaxed);
        let batch_n = SUBMIT_DIAG.batch_count.swap(0, Ordering::Relaxed);
        let pres_n = SUBMIT_DIAG.present_count.swap(0, Ordering::Relaxed);
        let sync_n = SUBMIT_DIAG.sync_count.swap(0, Ordering::Relaxed);
        let enq_jobs = SUBMIT_DIAG.enq_jobs.swap(0, Ordering::Relaxed);
        let enq_nonempty = SUBMIT_DIAG.enq_nonempty.swap(0, Ordering::Relaxed);
        let enq_max_d = SUBMIT_DIAG.enq_max_depth.swap(0, Ordering::Relaxed);
        let enq_d_sum = SUBMIT_DIAG.enq_depth_sum.swap(0, Ordering::Relaxed);
        let pop_jobs = SUBMIT_DIAG.pop_jobs.swap(0, Ordering::Relaxed);
        let pop_back = SUBMIT_DIAG.pop_backlog_hits.swap(0, Ordering::Relaxed);
        let pop_max_d = SUBMIT_DIAG.pop_max_depth.swap(0, Ordering::Relaxed);
        let coal_up = SUBMIT_DIAG.coalesced_uploads.swap(0, Ordering::Relaxed);
        let coal_batch = SUBMIT_DIAG.coalesced_batches.swap(0, Ordering::Relaxed);
        let qlat_ns = SUBMIT_DIAG.qlat_ns.swap(0, Ordering::Relaxed);
        let qlat_max_ns = SUBMIT_DIAG.qlat_max_ns.swap(0, Ordering::Relaxed);
        let tot_ns = idle_ns.saturating_add(late_ns).saturating_add(busy_ns).max(1);
        let idle_pct = 100.0 * (idle_ns.saturating_add(late_ns) as f64) / (tot_ns as f64);
        let max_depth = enq_max_d.max(pop_max_d);
        let avg_depth = if enq_jobs > 0 { enq_d_sum as f64 / enq_jobs as f64 } else { 0.0 };
        let qlat_avg_ms = if pop_jobs > 0 { qlat_ns as f64 / 1e6 / pop_jobs as f64 } else { 0.0 };
        tracing::info!(
            "metal submit diag (5s): idle={:.1}% (idle_ms={:.1}, late_ms={:.1}, waits={}, max_idle_ms={:.2}) \
             busy_ms={:.1} (batch={:.1}/{}, uploads={:.1}, signal={:.1}, present={:.1}/{}, sync={:.1}/{}) | \
             backlog: enq={}, enq_nonempty={}, pop_backlog={}, max_depth={}, avg_depth={:.2}, \
             qlat_avg_ms={:.3}, qlat_max_ms={:.2}, coal_up={}, coal_batch={}",
            idle_pct,
            idle_ns as f64 / 1e6,
            late_ns as f64 / 1e6,
            idle_waits,
            idle_max_ns as f64 / 1e6,
            busy_ns as f64 / 1e6,
            busy_batch_ns as f64 / 1e6,
            batch_n,
            busy_up_ns as f64 / 1e6,
            busy_sig_ns as f64 / 1e6,
            busy_pres_ns as f64 / 1e6,
            pres_n,
            busy_sync_ns as f64 / 1e6,
            sync_n,
            enq_jobs,
            enq_nonempty,
            pop_back,
            max_depth,
            avg_depth,
            qlat_avg_ms,
            qlat_max_ns as f64 / 1e6,
            coal_up,
            coal_batch,
        );
    }
    if present_wait_diag_on() {
        let async_c = PRESENT_DIAG.async_calls.swap(0, Ordering::Relaxed);
        let bp_waits = PRESENT_DIAG.backpressure_waits.swap(0, Ordering::Relaxed);
        let wait_ns = PRESENT_DIAG.wait_ns.swap(0, Ordering::Relaxed);
        let wait_max_ns = PRESENT_DIAG.wait_max_ns.swap(0, Ordering::Relaxed);
        let sync_c = PRESENT_DIAG.sync_calls.swap(0, Ordering::Relaxed);
        let sync_ns = PRESENT_DIAG.sync_total_ns.swap(0, Ordering::Relaxed);
        let sync_max_ns = PRESENT_DIAG.sync_max_ns.swap(0, Ordering::Relaxed);
        let fc: [u64; 3] = std::array::from_fn(|i| PRESENT_DIAG.flush_calls[i].swap(0, Ordering::Relaxed));
        let fns: [u64; 3] = std::array::from_fn(|i| PRESENT_DIAG.flush_ns[i].swap(0, Ordering::Relaxed));
        let fmax: [u64; 3] = std::array::from_fn(|i| PRESENT_DIAG.flush_max_ns[i].swap(0, Ordering::Relaxed));
        let fq: [u64; 3] = std::array::from_fn(|i| PRESENT_DIAG.flush_qdepth_sum[i].swap(0, Ordering::Relaxed));
        let sft_c = PRESENT_DIAG.sft_calls.swap(0, Ordering::Relaxed);
        let sft_f = PRESENT_DIAG.sft_needed_flush.swap(0, Ordering::Relaxed);
        let avg_q0 = if fc[0] > 0 { fq[0] as f64 / fc[0] as f64 } else { 0.0 };
        tracing::info!(
            "metal present/flush diag (5s): async_pres={} (waits={}, wait_ms={:.2}, max_ms={:.2}) \
             sync_pres={} (total_ms={:.2}, max_ms={:.2}) | \
             flush_submits: sft(n={}, ms={:.2}, max={:.2}, avg_q={:.2}) \
             sync_pres(n={}, ms={:.2}, max={:.2}) other(n={}, ms={:.2}, max={:.2}) | \
             serial_for_token(calls={}, flushed={})",
            async_c,
            bp_waits,
            wait_ns as f64 / 1e6,
            wait_max_ns as f64 / 1e6,
            sync_c,
            sync_ns as f64 / 1e6,
            sync_max_ns as f64 / 1e6,
            fc[0],
            fns[0] as f64 / 1e6,
            fmax[0] as f64 / 1e6,
            avg_q0,
            fc[1],
            fns[1] as f64 / 1e6,
            fmax[1] as f64 / 1e6,
            fc[2],
            fns[2] as f64 / 1e6,
            fmax[2] as f64 / 1e6,
            sft_c,
            sft_f,
        );
    }
    if exec_diag_on() {
        let calls = EXEC_DIAG.calls.swap(0, Ordering::Relaxed);
        let lists = EXEC_DIAG.lists_sum.swap(0, Ordering::Relaxed);
        let segs = EXEC_DIAG.segs_sum.swap(0, Ordering::Relaxed);
        let tot = EXEC_DIAG.total_ns.swap(0, Ordering::Relaxed);
        let max_ns = EXEC_DIAG.max_ns.swap(0, Ordering::Relaxed);
        let drain = EXEC_DIAG.drain_ns.swap(0, Ordering::Relaxed);
        let heaps = EXEC_DIAG.sync_heaps_ns.swap(0, Ordering::Relaxed);
        let shadow = EXEC_DIAG.shadow_ns.swap(0, Ordering::Relaxed);
        let upload = EXEC_DIAG.upload_ns.swap(0, Ordering::Relaxed);
        let comp = EXEC_DIAG.complete_ns.swap(0, Ordering::Relaxed);
        let slock = EXEC_DIAG.state_lock_ns.swap(0, Ordering::Relaxed);
        let push = EXEC_DIAG.push_ns.swap(0, Ordering::Relaxed);
        let pump = EXEC_DIAG.pump_ns.swap(0, Ordering::Relaxed);
        tracing::info!(
            "metal execute diag (5s, per-frame ms): calls={} (lists={}, segs={}) total={:.2}ms/fr (max_call={:.2}ms) \
             [drain={:.2}, sync_heaps={:.2}, shadow={:.2}, upload={:.2}, complete={:.2}, state_wait={:.2}, push={:.2}, pump={:.2}]",
            calls,
            lists,
            segs,
            tot as f64 / 1e6 / f,
            max_ns as f64 / 1e6,
            drain as f64 / 1e6 / f,
            heaps as f64 / 1e6 / f,
            shadow as f64 / 1e6 / f,
            upload as f64 / 1e6 / f,
            comp as f64 / 1e6 / f,
            slock as f64 / 1e6 / f,
            push as f64 / 1e6 / f,
            pump as f64 / 1e6 / f,
        );
        if crate::helpers::on() {
            let [runs, pieces, helped, waited, waits] = crate::helpers::take_counts().map(|n| n as f64 / f);
            tracing::info!(
                "metal submit helpers (5s, per frame): runs={runs:.1} pieces={pieces:.1} of them by helpers={helped:.1}, \
                 the caller waited for helpers {waits:.1} times, {:.3} ms",
                waited / 1e6,
            );
        }
        let acq: [u64; 8] = std::array::from_fn(|i| STATE_DIAG.acquires[i].swap(0, Ordering::Relaxed));
        let cont: [u64; 8] = std::array::from_fn(|i| STATE_DIAG.contended[i].swap(0, Ordering::Relaxed));
        let wns: [u64; 8] = std::array::from_fn(|i| STATE_DIAG.wait_ns[i].swap(0, Ordering::Relaxed));
        let wmax: [u64; 8] = std::array::from_fn(|i| STATE_DIAG.wait_max_ns[i].swap(0, Ordering::Relaxed));
        let try_m = STATE_DIAG.try_misses.swap(0, Ordering::Relaxed);
        let tot_a: u64 = acq.iter().sum();
        let tot_c: u64 = cont.iter().sum();
        let tot_w: u64 = wns.iter().sum();
        tracing::info!(
            "metal state-lock diag (5s): contended={}/{} wait_ms={:.2} (try_misses={}) \
             by_caller[exec={}/{:.2}/{:.2}, upload={}/{:.2}/{:.2}, signal={}/{:.2}/{:.2}, \
             wait={}/{:.2}/{:.2}, run_ready={}/{:.2}/{:.2}, submit={}/{:.2}/{:.2}, comp={}/{:.2}/{:.2}]",
            tot_c,
            tot_a,
            tot_w as f64 / 1e6,
            try_m,
            cont[0], wns[0] as f64 / 1e6, wmax[0] as f64 / 1e6,
            cont[1], wns[1] as f64 / 1e6, wmax[1] as f64 / 1e6,
            cont[2], wns[2] as f64 / 1e6, wmax[2] as f64 / 1e6,
            cont[3], wns[3] as f64 / 1e6, wmax[3] as f64 / 1e6,
            cont[4], wns[4] as f64 / 1e6, wmax[4] as f64 / 1e6,
            cont[5], wns[5] as f64 / 1e6, wmax[5] as f64 / 1e6,
            cont[6], wns[6] as f64 / 1e6, wmax[6] as f64 / 1e6,
        );
    }
}

/// Lock-free submission token tracking so deferred unmaps (`memory::unwrap_deferred`)
/// capture an exact FIFO ordering token without stalling on `flush_submits()`.
static ENQUEUED_SEQ: AtomicU64 = AtomicU64::new(0);
static COMMITTED_SEQ: AtomicU64 = AtomicU64::new(0);
static FINISHED_SEQ: AtomicU64 = AtomicU64::new(0);
static COMMITTED_MAP: Mutex<VecDeque<(u64, u64)>> = Mutex::new(VecDeque::new());

fn record_committed_token(seq: u64, serial: u64) {
    if seq == 0 {
        return;
    }
    COMMITTED_MAP.lock().unwrap_or_else(|e| e.into_inner()).push_back((seq, serial));
    COMMITTED_SEQ.fetch_max(seq, Ordering::Release);
}

/// Advances [`FINISHED_SEQ`] for all committed submission tokens whose Metal
/// command buffer serial has completed on the GPU.
pub(crate) fn advance_finished_tokens() {
    let Some(m) = super::metal() else { return };
    let done = m.completed();
    let mut advanced = 0u64;
    {
        let mut map = COMMITTED_MAP.lock().unwrap_or_else(|e| e.into_inner());
        while map.front().is_some_and(|&(_, serial)| serial <= done) {
            if let Some((seq, _)) = map.pop_front() {
                advanced = advanced.max(seq);
            }
        }
        // Publish before unlocking. A reader must not observe a dequeued
        // entry without also being able to observe its completion.
        if advanced != 0 && crate::rc_xmem() {
            FINISHED_SEQ.fetch_max(advanced, Ordering::Release);
        }
    }
    if advanced != 0 && !crate::rc_xmem() {
        FINISHED_SEQ.fetch_max(advanced, Ordering::Release);
    }
}

/// Monotonic token covering every GPU submission enqueued so far (zero locks/stalls).
pub(crate) fn pending_token() -> u64 {
    ENQUEUED_SEQ.load(Ordering::Acquire)
}

/// Whether all GPU work covered by `token` has completed on the GPU.
pub(crate) fn token_finished(token: u64) -> bool {
    if token == 0 || FINISHED_SEQ.load(Ordering::Acquire) >= token {
        return true;
    }
    advance_finished_tokens();
    FINISHED_SEQ.load(Ordering::Acquire) >= token
}

/// Resolves `token` to the Metal command-buffer serial that must complete before
/// all work up to `token` is done, flushing the submit queue only if `token` has
/// not yet been committed. Returns `None` if already finished.
pub(crate) fn serial_for_token(token: u64) -> Option<u64> {
    let diag = present_wait_diag_on();
    if diag {
        PRESENT_DIAG.sft_calls.fetch_add(1, Ordering::Relaxed);
    }
    if token_finished(token) {
        return None;
    }
    if COMMITTED_SEQ.load(Ordering::Acquire) < token {
        if diag {
            PRESENT_DIAG.sft_needed_flush.fetch_add(1, Ordering::Relaxed);
        }
        flush_submits_tagged(FlushCaller::SerialForToken);
    }
    if token_finished(token) {
        return None;
    }
    let map = COMMITTED_MAP.lock().unwrap_or_else(|e| e.into_inner());
    map.iter().find(|&&(seq, _)| seq >= token).map(|&(_, serial)| serial)
}

struct CompletionState {
    /// By serial, in order.
    owed: VecDeque<(u64, Owed)>,
    last: u64,
}

static STATE: Mutex<State> = Mutex::new(State { refreshed: u64::MAX, held: Held::new() });
static SUBMIT: Mutex<VecDeque<QueuedSubmit>> = Mutex::new(VecDeque::new());
static SUBMIT_CV: Condvar = Condvar::new();
static PENDING_PRESENTS: Mutex<u64> = Mutex::new(0);
static PRESENT_CV: Condvar = Condvar::new();
static COMPLETION: Mutex<CompletionState> = Mutex::new(CompletionState { owed: VecDeque::new(), last: 0 });
/// Held by the one thread that pays. What a finished serial owes leaves [`COMPLETION`] before it is paid, and paying
/// takes a while where a texture is copied into title memory (`crate::texback`). A second thread that paid meanwhile
/// told the title of later work first, and the copy was not there yet.
static PAYING: Mutex<()> = Mutex::new(());
/// Wakes the completion thread when something is owed, or work stays held.
static OWING: Condvar = Condvar::new();
static STREAM_ERRORS: AtomicU64 = AtomicU64::new(0);
static LAST_COMMITTED_SERIAL: AtomicU64 = AtomicU64::new(0);

fn gpu_is_busy() -> bool {
    let last = LAST_COMMITTED_SERIAL.load(Ordering::Relaxed);
    last > 0 && super::metal().is_some_and(|m| m.completed() < last)
}

/// `WINMAC_METAL_GATHER=<microseconds>` (off unless set; 2000 is what the logs suggest): while the GPU still has
/// `WINMAC_METAL_GATHER_DEPTH` (2 unless set) submissions or more before it, a batch waits up to that long for
/// the next one, so both go to Metal as one command buffer, as batches that are queued together do already. Each
/// command buffer costs about 0.2 ms of CPU, most of it on Metal's own threads. The GPU does not run dry
/// meanwhile, but what the first batch owes (labels, fence values) is paid only when the joined one is done.
fn gather_most() -> Option<Duration> {
    static MOST: OnceLock<Option<Duration>> = OnceLock::new();
    *MOST.get_or_init(|| {
        let most = gather_limit(std::env::var("WINMAC_METAL_GATHER").ok().as_deref());
        if let Some(most) = most {
            tracing::info!(
                most_us = most.as_micros() as u64,
                depth = gather_depth(),
                "WINMAC_METAL_GATHER: a batch waits for the next one while the GPU has enough submissions before it"
            );
        }
        most
    })
}

/// Policy of [`gather_most`]: none for nothing, 0 or what is no number; 8 ms at most.
fn gather_limit(raw: Option<&str>) -> Option<Duration> {
    let us = raw?.trim().parse::<u64>().ok()?.min(8_000);
    (us > 0).then(|| Duration::from_micros(us))
}

fn gather_depth() -> u64 {
    static DEPTH: OnceLock<u64> = OnceLock::new();
    *DEPTH.get_or_init(|| {
        std::env::var("WINMAC_METAL_GATHER_DEPTH").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(2).max(1)
    })
}

/// The submit worker waits in [`gather`]: a finished serial must wake it.
static GATHERING: AtomicBool = AtomicBool::new(false);
/// Batches that waited, and why the wait ended: another job, enough words, the GPU caught up, time.
static GATHER_WAITS: AtomicU64 = AtomicU64::new(0);
static GATHER_ENDS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static GATHER_JOINED: AtomicU64 = AtomicU64::new(0);
static GATHER_NS: AtomicU64 = AtomicU64::new(0);
static GATHER_SIGNALS: AtomicU64 = AtomicU64::new(0);

/// `WINMAC_METAL_GATHER_SIGNALS=0`: a title's `Signal` between two batches ends the gathering. Unset: it rides
/// along and is paid with the joined command buffer (later than alone, never earlier; the title may see a fence
/// late, as with any slower GPU, and nothing waits for it longer than the gathering may last).
fn gather_signals() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("WINMAC_METAL_GATHER_SIGNALS").map_or(true, |v| v.trim() != "0"))
}

/// Whether one more batch could still join `words` words and the jobs queued behind them; else why not (the
/// place in [`GATHER_ENDS`]).
fn gather_room(words: usize, queued: &VecDeque<QueuedSubmit>, limit: usize, signals: bool) -> Result<(), usize> {
    let mut sum = words;
    for x in queued {
        match &x.job {
            SubmitJob::Batch { words, .. } if !words.is_empty() => sum += 1 + words.len(),
            SubmitJob::Signal { .. } if signals => {}
            _ => return Err(0),
        }
    }
    if sum < limit { Ok(()) } else { Err(1) }
}

/// Signals before a batch that is going to join `words` words are owed by that batch, before its own: the code
/// that joins batches then finds them side by side. The others stay where they are. How many moved.
fn gather_fold(words: usize, q: &mut VecDeque<QueuedSubmit>, limit: usize) -> usize {
    let (mut sum, mut at, mut moved) = (words, 0, 0);
    loop {
        let n = q.iter().skip(at).take_while(|x| matches!(x.job, SubmitJob::Signal { .. })).count();
        match q.get(at + n).map(|x| &x.job) {
            Some(SubmitJob::Batch { words: next, .. }) if !next.is_empty() && sum + next.len() <= limit => {
                sum += 1 + next.len();
            }
            _ => return moved,
        }
        let (mut signals, mut ids) = (Vec::new(), Vec::new());
        for x in q.drain(at..at + n) {
            if let SubmitJob::Signal { fence, value, pending_id } = x.job {
                signals.push((fence, value));
                ids.push(pending_id);
            }
        }
        if let Some(SubmitJob::Batch { owed, .. }) = q.get_mut(at).map(|x| &mut x.job) {
            signals.append(&mut owed.signals);
            owed.signals = signals;
            ids.append(&mut owed.pending_ids);
            owed.pending_ids = ids;
        }
        moved += n;
        at += 1;
    }
}

/// Waits, with the queue's lock, until something ends the gathering ([`gather_most`]); the batches that came
/// meanwhile stay queued for the code that joins them.
fn gather<'a>(
    mut q: std::sync::MutexGuard<'a, VecDeque<QueuedSubmit>>,
    cv: &Condvar,
    words: usize,
    limit: usize,
    most: Duration,
    signals: bool,
    deep_enough: impl Fn() -> bool,
) -> std::sync::MutexGuard<'a, VecDeque<QueuedSubmit>> {
    if !deep_enough() {
        return q;
    }
    let began = std::time::Instant::now();
    GATHERING.store(true, Ordering::Relaxed);
    let mut waited = false;
    let end = loop {
        if let Err(why) = gather_room(words, &q, limit, signals) {
            break why;
        }
        if !deep_enough() {
            break 2;
        }
        let Some(left) = most.checked_sub(began.elapsed()).filter(|d| !d.is_zero()) else { break 3 };
        waited = true;
        q = cv.wait_timeout(q, left).unwrap_or_else(|e| e.into_inner()).0;
    };
    GATHERING.store(false, Ordering::Relaxed);
    if signals {
        GATHER_SIGNALS.fetch_add(gather_fold(words, &mut q, limit) as u64, Ordering::Relaxed);
    }
    if waited {
        GATHER_WAITS.fetch_add(1, Ordering::Relaxed);
        GATHER_ENDS[end].fetch_add(1, Ordering::Relaxed);
        GATHER_NS.fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
        let joined = q.iter().take_while(|x| matches!(&x.job, SubmitJob::Batch { words, .. } if !words.is_empty())).count();
        GATHER_JOINED.fetch_add(joined as u64, Ordering::Relaxed);
    }
    q
}

/// A serial finished: the submit worker looks again whether the GPU still has enough before it. The lock keeps
/// the wake from falling between its look and its wait.
fn gather_wake() {
    if GATHERING.load(Ordering::Relaxed) {
        drop(SUBMIT.lock().unwrap_or_else(|e| e.into_inner()));
        SUBMIT_CV.notify_one();
    }
}

/// While work stays held, the completion thread tests it again this often: a
/// title's CPU store may let it go with no call of ours (titles wait for the GPU
/// by reading a fence's memory), as the D3D12 path's 2 ms timer does.
const HELD_POLL: Duration = Duration::from_millis(1);
const IDLE_POLL: Duration = Duration::from_millis(50);
static HOLDING: AtomicBool = AtomicBool::new(false);
/// Pieces of held work the completion thread's 1 ms test has run.
static POLL_RUNS: AtomicU64 = AtomicU64::new(0);

/// `WINMAC_METAL_HELD_POLL=1`: while work is held behind a wait, the completion thread
/// tests it every millisecond instead of every 50, and a fence's CPU Signal and a read of its completed value run
/// held work that is ready (`crate::queue::pump_held`). Off unless set.
pub(crate) fn held_poll() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_HELD_POLL"))
}

/// Pieces run by the 1 ms test since the last call (`WINMAC_METAL_HELD_POLL`).
pub(crate) fn take_poll_runs() -> u64 {
    POLL_RUNS.swap(0, Ordering::Relaxed)
}

fn state_from(caller: StateCaller) -> std::sync::MutexGuard<'static, State> {
    if !exec_diag_on() {
        return STATE.lock().unwrap_or_else(|e| e.into_inner());
    }
    let idx = caller as usize;
    STATE_DIAG.acquires[idx].fetch_add(1, Ordering::Relaxed);
    match STATE.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let t0 = std::time::Instant::now();
            let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let ns = t0.elapsed().as_nanos() as u64;
            STATE_DIAG.contended[idx].fetch_add(1, Ordering::Relaxed);
            STATE_DIAG.wait_ns[idx].fetch_add(ns, Ordering::Relaxed);
            STATE_DIAG.wait_max_ns[idx].fetch_max(ns, Ordering::Relaxed);
            g
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn state() -> std::sync::MutexGuard<'static, State> {
    state_from(StateCaller::Other)
}

fn try_state() -> Option<std::sync::MutexGuard<'static, State>> {
    match STATE.try_lock() {
        Ok(s) => Some(s),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => {
            if exec_diag_on() {
                STATE_DIAG.try_misses.fetch_add(1, Ordering::Relaxed);
            }
            None
        }
    }
}

/// `WINMAC_METAL_ASYNC_REAP=1` (or `WINMAC_PHASE10_MEM_OPT=1`, default off):
/// offloads `super::memory::reap(frame, last)` from the `winmac metal submit`
/// worker thread onto a dedicated background `"winmac-metal-reaper"` FIFO thread
/// after snapshotting `COMPLETION.last` synchronously at the present commit point,
/// so `governor::look`, periodic `texture::evict_unused`, `GRAVE` releases, and
/// `VirtualFree` never stall command-buffer submission or drawable presentation.
fn async_reap_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::phase10_with_alias("WINMAC_METAL_ASYNC_REAP", None);
        if on {
            tracing::info!(
                "WINMAC_METAL_ASYNC_REAP=1: offloading memory::reap() from the Metal submit thread onto a dedicated background reaper thread"
            );
        }
        on
    })
}

fn push_reap_fifo(q: &mut VecDeque<(u64, u64)>, frame: u64, last: u64) {
    q.push_back((frame, last));
}

fn drain_reap_fifo(q: &mut VecDeque<(u64, u64)>, out: &mut Vec<(u64, u64)>) {
    out.clear();
    out.extend(q.drain(..));
}

fn enqueue_async_reap(frame: u64, last: u64) -> bool {
    type ReaperQueue = (Mutex<VecDeque<(u64, u64)>>, Condvar);
    static REAPER: OnceLock<Option<Arc<ReaperQueue>>> = OnceLock::new();
    let Some(shared) = REAPER.get_or_init(|| {
        let state = Arc::new((Mutex::new(VecDeque::with_capacity(16)), Condvar::new()));
        let worker = state.clone();
        std::thread::Builder::new()
            .name("winmac-metal-reaper".into())
            .spawn(move || {
                crate::thread_class::enter(crate::thread_class::Group::Reaper);
                let (lock, cv) = &*worker;
                let mut batch = Vec::with_capacity(16);
                loop {
                    {
                        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while q.is_empty() {
                            q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                        drain_reap_fifo(&mut q, &mut batch);
                    }
                    for &(f, serial) in &batch {
                        super::memory::reap(f, serial);
                    }
                }
            })
            .ok()
            .map(|_| state)
    }) else {
        return false;
    };
    let (lock, cv) = &**shared;
    let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
    push_reap_fifo(&mut q, frame, last);
    drop(q);
    cv.notify_one();
    true
}

/// At a present of frame `frame` (called on `winmac metal submit` or after
/// `flush_submits`, so all prior submissions are already committed): reaps
/// finished deferred frees.
fn note_present_on_submit(frame: u64) {
    if super::metal().is_none() {
        return;
    }
    let last = COMPLETION.lock().unwrap_or_else(|e| e.into_inner()).last;
    if async_reap_on() && enqueue_async_reap(frame, last) {
        return;
    }
    super::memory::reap(frame, last);
}

/// Enqueues a present onto the async Metal submit worker so `PresentX` never
/// stalls the title's render thread waiting for command-buffer encoding or
/// drawable acquisition; runs synchronously only when attaching or refitting
/// the window layer (`macdrv->on_main_thread`) and caps async presents at 1.
/// `marks`: which of the two hold PQ codes (`crate::hdr`), 0 without HDR.
pub(crate) fn present(
    frame: u64,
    size: Option<(u32, u32)>,
    texture: Option<Arc<super::texture::MetalTexture>>,
    overlay: Option<Arc<super::texture::MetalTexture>>,
    marks: u64,
) {
    // mac: the auto-exposure's step (`WINMAC_EXPOSURE_REALTIME`), which
    // `queue::present`, that calls this, has taken already.
    crate::exposure_rate::presented_on_metal();
    crate::screen_effects::presented();
    // `WINMAC_WIRE_OVERLAY`: wires no upscale drew this frame go, unless work held behind a wait may still
    // bring its upscale.
    if super::wire_overlay::on()
        && let Some(s) = try_state()
        && s.held.is_empty()
    {
        super::wire_overlay::presented();
    }
    let Some(m) = super::metal() else {
        return;
    };
    let diag = present_wait_diag_on();
    let began = submit_trace::start();
    if super::should_sync_present(m.has_layer(), frame, super::event_refit()) {
        let t0 = diag.then(std::time::Instant::now);
        flush_submits_tagged(FlushCaller::SyncPresent);
        note_present_on_submit(frame);
        let tex_h = texture.as_ref().map_or(0, |t| t.handle);
        let ov_h = overlay.as_ref().map_or(0, |t| t.handle);
        m.present(frame, size, tex_h, ov_h, marks);
        if began != 0 {
            submit_trace::note(began, Stage::Present, 1, frame, submit_trace::now() - began);
        }
        if let Some(t0) = t0 {
            let ns = t0.elapsed().as_nanos() as u64;
            PRESENT_DIAG.sync_calls.fetch_add(1, Ordering::Relaxed);
            PRESENT_DIAG.sync_total_ns.fetch_add(ns, Ordering::Relaxed);
            PRESENT_DIAG.sync_max_ns.fetch_max(ns, Ordering::Relaxed);
        }
        return;
    }
    if diag {
        PRESENT_DIAG.async_calls.fetch_add(1, Ordering::Relaxed);
    }
    {
        let mut pending = PENDING_PRESENTS.lock().unwrap_or_else(|e| e.into_inner());
        if *pending >= 1 {
            let t0 = diag.then(std::time::Instant::now);
            while *pending >= 1 {
                pending = PRESENT_CV.wait(pending).unwrap_or_else(|e| e.into_inner());
            }
            if let Some(t0) = t0 {
                let ns = t0.elapsed().as_nanos() as u64;
                PRESENT_DIAG.backpressure_waits.fetch_add(1, Ordering::Relaxed);
                PRESENT_DIAG.wait_ns.fetch_add(ns, Ordering::Relaxed);
                PRESENT_DIAG.wait_max_ns.fetch_max(ns, Ordering::Relaxed);
            }
        }
        *pending += 1;
    }
    if began != 0 {
        submit_trace::note(began, Stage::Present, 0, frame, submit_trace::now() - began);
    }
    enqueue_submit(SubmitJob::Present { frame, size, texture, overlay, marks });
}

/// Diagnostic (`WINMAC_METAL_SYNC=1`, off by default): each submission
/// waits until the GPU ran it, so the GPU never lags the title.
fn sync() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_SYNC"))
}

/// A memory value the title's waits read.
fn read(address: u64, bytes: u8) -> Option<u64> {
    let mut b = [0u8; 8];
    crate::host::read_into(address as *const u8, &mut b[..usize::from(bytes)]).then(|| u64::from_le_bytes(b))
}

fn assign_submit_seq(job: &mut SubmitJob) {
    match job {
        SubmitJob::Batch { seq, .. } | SubmitJob::Uploads { seq, .. } => {
            *seq = ENQUEUED_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
        }
        _ => {}
    }
}

/// `WINMAC_SUBMIT_TRACE`: `job` joins the submit thread's queue now.
#[inline]
fn trace_queued(job: &SubmitJob) {
    if submit_trace::on() {
        let (kind, number, words) = job.told();
        submit_trace::note(submit_trace::now(), Stage::Queued, kind, number, words);
    }
}

fn enqueue_submit(mut job: SubmitJob) {
    workers();
    let diag = submit_diag_on();
    let enq_ns = if diag || crate::anti_lag::on() { diag_now_ns() } else { 0 };
    let mut q = SUBMIT.lock().unwrap_or_else(|e| e.into_inner());
    if diag && !q.is_empty() {
        SUBMIT_DIAG.enq_nonempty.fetch_add(1, Ordering::Relaxed);
    }
    assign_submit_seq(&mut job);
    trace_queued(&job);
    q.push_back(QueuedSubmit { enq_ns, job });
    if diag {
        let d = q.len() as u64;
        SUBMIT_DIAG.enq_jobs.fetch_add(1, Ordering::Relaxed);
        SUBMIT_DIAG.enq_depth_sum.fetch_add(d, Ordering::Relaxed);
        SUBMIT_DIAG.enq_max_depth.fetch_max(d, Ordering::Relaxed);
    }
    SUBMIT_CV.notify_one();
}

fn enqueue_submits(jobs: Vec<SubmitJob>) {
    if jobs.is_empty() {
        return;
    }
    workers();
    let diag = submit_diag_on();
    let enq_ns = if diag || crate::anti_lag::on() { diag_now_ns() } else { 0 };
    let pushed = jobs.len() as u64;
    let mut q = SUBMIT.lock().unwrap_or_else(|e| e.into_inner());
    if diag && !q.is_empty() {
        SUBMIT_DIAG.enq_nonempty.fetch_add(1, Ordering::Relaxed);
    }
    for mut job in jobs {
        assign_submit_seq(&mut job);
        trace_queued(&job);
        q.push_back(QueuedSubmit { enq_ns, job });
    }
    if diag {
        let d = q.len() as u64;
        SUBMIT_DIAG.enq_jobs.fetch_add(pushed, Ordering::Relaxed);
        SUBMIT_DIAG.enq_depth_sum.fetch_add(d.saturating_mul(pushed), Ordering::Relaxed);
        SUBMIT_DIAG.enq_max_depth.fetch_max(d, Ordering::Relaxed);
    }
    SUBMIT_CV.notify_one();
}

/// Opt-in immediate chunk streaming under `WINMAC_CITY_UPLOAD_OPT=1` (`WINMAC_M4_STREAM_CHUNKS=1`,
/// default `0`): enqueues `prefix` and each resolved chunk immediately while keeping the outer
/// `BUILDING.read()` and `WrapCacheGuard` held across `held.pump(...)`.
fn stream_chunks_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_M4_STREAM_CHUNKS");
        if on {
            tracing::info!(
                "WINMAC_M4_STREAM_CHUNKS=1: streaming resolved batches immediately under outer BUILDING.read()"
            );
        }
        on
    })
}

/// Waits until all queued submissions have been committed to the Metal command queue.
#[allow(dead_code)]
pub(crate) fn flush_submits() {
    flush_submits_tagged(FlushCaller::Other);
}

fn flush_submits_tagged(caller: FlushCaller) {
    if super::metal().is_none() {
        return;
    }
    workers();
    let pdiag = present_wait_diag_on();
    let sdiag = submit_diag_on();
    let t0 = pdiag.then(std::time::Instant::now);
    let enq_ns = if sdiag || crate::anti_lag::on() { diag_now_ns() } else { 0 };
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let qdepth_before = {
        let mut q = SUBMIT.lock().unwrap_or_else(|e| e.into_inner());
        let before = q.len() as u64;
        if sdiag && before > 0 {
            SUBMIT_DIAG.enq_nonempty.fetch_add(1, Ordering::Relaxed);
        }
        let job = SubmitJob::Sync(pair.clone());
        trace_queued(&job);
        q.push_back(QueuedSubmit { enq_ns, job });
        if sdiag {
            let d = q.len() as u64;
            SUBMIT_DIAG.enq_jobs.fetch_add(1, Ordering::Relaxed);
            SUBMIT_DIAG.enq_depth_sum.fetch_add(d, Ordering::Relaxed);
            SUBMIT_DIAG.enq_max_depth.fetch_max(d, Ordering::Relaxed);
        }
        SUBMIT_CV.notify_one();
        before
    };
    let (lock, cv) = &*pair;
    let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
    while !*done {
        done = cv.wait(done).unwrap_or_else(|e| e.into_inner());
    }
    if let Some(t0) = t0 {
        let ns = t0.elapsed().as_nanos() as u64;
        let idx = caller as usize;
        PRESENT_DIAG.flush_calls[idx].fetch_add(1, Ordering::Relaxed);
        PRESENT_DIAG.flush_ns[idx].fetch_add(ns, Ordering::Relaxed);
        PRESENT_DIAG.flush_max_ns[idx].fetch_max(ns, Ordering::Relaxed);
        PRESENT_DIAG.flush_qdepth_sum[idx].fetch_add(qdepth_before, Ordering::Relaxed);
    }
}

/// Pays what every finished serial owes outside any queue lock; returns whether
/// anything was finished. While another thread pays, it leaves the rest to the
/// completion thread: a thread of the title's never waits here.
fn complete() -> bool {
    PAYING.try_lock().is_ok_and(complete_in)
}

/// [`complete`], by the thread whose turn it is ([`PAYING`]).
fn complete_in(_turn: std::sync::MutexGuard<'static, ()>) -> bool {
    let Some(m) = super::metal() else { return false };
    advance_finished_tokens();
    let done = m.completed();
    let finished: Vec<Owed> = {
        let mut c = COMPLETION.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        while c.owed.front().is_some_and(|(serial, _)| *serial <= done) {
            let (serial, mut owed) = c.owed.pop_front().unwrap();
            if super::recovery::failed(serial) {
                (owed.lost, owed.serial) = (true, serial);
            }
            out.push(owed);
        }
        out
    };
    if finished.is_empty() {
        return false;
    }
    for owed in finished {
        pay(owed);
    }
    true
}

/// What submissions that have ended brought to the card and has to be brought again, as one of them was lost
/// ([`super::once`]), and whether there is any: looked at before every submission.
static ONCE: Mutex<super::once::Kept<Vec<super::texture::Staging>>> = Mutex::new(super::once::Kept::new());
static ONCE_WAITS: AtomicBool = AtomicBool::new(false);
/// The title's textures that are uploaded anew as an upload of them was lost, since the log said so.
static FED_ANEW: AtomicU64 = AtomicU64::new(0);

/// Submission `owed` has ended: what only it brings to the card is kept if it has to be brought again; the staging memory that is
/// not needed any more comes back. Told of all submissions in their order.
fn once_ended(owed: &mut Owed) -> Vec<super::texture::Staging> {
    let staging = std::mem::take(&mut owed.staging);
    if owed.lost {
        let lists: usize = owed.segments.iter().map(|s| s.feed_anew()).sum();
        let anew = lists + staging.iter().map(super::texture::Staging::feed_anew).sum::<usize>();
        FED_ANEW.fetch_add(anew as u64, Ordering::Relaxed);
    }
    let (once, mut gone): (Vec<_>, Vec<_>) = staging.into_iter().partition(|s| !s.kept().is_empty());
    if owed.lost || !once.is_empty() {
        let mut kept = ONCE.lock().unwrap_or_else(|e| e.into_inner());
        if once.is_empty() {
            kept.lost_empty();
        } else {
            gone.extend(kept.ended(owed.lost, owed.tries, once).into_iter().flatten());
        }
        ONCE_WAITS.store(kept.waits(), Ordering::Release);
    }
    gone
}

/// Whether everything the submissions so far owed has been paid; waits for it for up to `patience`. For the submit thread, which
/// alone adds to it. It does not pay itself: the thread that does goes on with held work right after.
fn all_paid(patience: Duration) -> bool {
    let began = std::time::Instant::now();
    loop {
        // (What one thread is paying has left `owed` already.)
        if PAYING.try_lock().is_ok_and(|_turn| COMPLETION.lock().unwrap_or_else(|e| e.into_inner()).owed.is_empty()) {
            return true;
        }
        if began.elapsed() >= patience {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Before the submit thread hands the bridge the next work: after an error, what `super::recovery::before_submit` does. Then what
/// lost submissions alone would have brought to the card is brought again, ahead of all that reads it ([`super::once`]).
fn before_submit(m: &super::Metal) {
    let last = LAST_COMMITTED_SERIAL.load(Ordering::Relaxed);
    let ran_dry = super::recovery::before_submit(m, last);
    if !ran_dry {
        if !ONCE_WAITS.load(Ordering::Acquire) {
            return;
        }
        // Paid too late for the submission before this.
        m.wait(last, Duration::from_millis(100));
    }
    // What an ended submission brought is known once it has been paid.
    if !all_paid(Duration::from_millis(if ran_dry { 200 } else { 20 })) {
        return;
    }
    let (kept, given_up) = {
        let mut kept = ONCE.lock().unwrap_or_else(|e| e.into_inner());
        ONCE_WAITS.store(false, Ordering::Release);
        (kept.take(), kept.given_up())
    };
    let anew = FED_ANEW.swap(0, Ordering::Relaxed);
    let (submissions, tries) = kept.as_ref().map_or((0, 0), |(jobs, tries)| (jobs.len(), *tries));
    let (mut stream, mut staging, mut count) = (super::Stream::default(), Vec::new(), [0; 3]);
    for job in kept.into_iter().flat_map(|(jobs, _)| jobs) {
        // Each was a submission of its own.
        if !staging.is_empty() {
            stream.barrier_own();
        }
        for once in job.iter().flat_map(super::texture::Staging::kept) {
            once.record(&mut stream, true);
            let n = once.count();
            count = std::array::from_fn(|i| count[i] + n[i]);
        }
        staging.extend(job);
    }
    if count == [0; 3] && anew == 0 {
        return;
    }
    let serial = (count != [0; 3]).then(|| m.submit_words(stream.sealed(), 0).ok()).flatten();
    tracing::warn!(
        serial,
        submissions,
        tries,
        levels = count[0],
        levels_taken_over = count[1],
        heap_entries = count[2],
        textures_uploaded_anew = anew,
        given_up,
        "WINMAC_M4_ERHOLUNG: what lost submissions alone would have brought to the card is brought again, ahead of the next one"
    );
    if let Some(serial) = serial {
        let mut c = COMPLETION.lock().unwrap_or_else(|e| e.into_inner());
        LAST_COMMITTED_SERIAL.fetch_max(serial, Ordering::Relaxed);
        c.last = c.last.max(serial);
        owe(&mut c.owed, serial, Owed { staging, tries, ..Default::default() });
        OWING.notify_one();
    }
}

fn pay(mut owed: Owed) {
    let mut texbacks = Vec::new();
    if owed.lost {
        if let Some(wanted) = &owed.wanted {
            super::recovery::tell_wanted(owed.serial, wanted);
        }
        let uploads = owed.staging.iter().filter(|s| s.is_memory()).count();
        super::recovery::tell(owed.serial, &owed.writes, &owed.signals, &owed.segments, uploads);
    }
    let _staging = once_ended(&mut owed);
    for seg in &owed.segments {
        seg.finish_downloads(owed.lost);
        if !owed.lost {
            texbacks.extend_from_slice(&seg.texbacks);
        }
    }
    if !texbacks.is_empty() {
        crate::texback::land_all_metal(&texbacks);
    }
    for (address, what, bytes) in owed.writes {
        what.write(address as *mut u8, bytes);
    }
    for (fence, value) in owed.signals {
        crate::fence::set(fence as This, value);
    }
    finish_pending(&owed.pending_ids);
}

const FIRST_MAX_SEGS: usize = 16;
const FIRST_MAX_WORDS: usize = 20_000;
const NEXT_MAX_SEGS: usize = 48;
const NEXT_MAX_WORDS: usize = 56_000;
const CITY_OPT_MAX_SEGS: usize = 192;

/// Selects `(max_segments, max_words)` for `submit_batch` chunking.
/// Keeps stock `20k / 56k` limits unless `WINMAC_CITY_UPLOAD_OPT=1` and Metal 4
/// batch coalescing (`merge_limit > 56_000`) are both active; when active and
/// the GPU is already busy (or after the first idle wake-up chunk), raises the
/// chunk budget to `(192, merge_limit)` so large city frames do not split into
/// 10+ mid-frame command buffers with extra inter-chunk barriers.
fn batch_chunk_limits(city_opt: bool, merge_limit: usize, first: bool, gpu_busy: bool) -> (usize, usize) {
    if !city_opt || merge_limit <= DEFAULT_MAX_MERGED_WORDS {
        if first { (FIRST_MAX_SEGS, FIRST_MAX_WORDS) } else { (NEXT_MAX_SEGS, NEXT_MAX_WORDS) }
    } else if first && !gpu_busy {
        (FIRST_MAX_SEGS, FIRST_MAX_WORDS)
    } else {
        (CITY_OPT_MAX_SEGS, merge_limit)
    }
}

/// Runs what may run, queueing ready batches to the async Metal submit worker:
/// the pieces it ran.
fn pump(s: &mut State) -> u32 {
    pump_with_prefix(s, None)
}

fn prealloc_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_PREALLOC_BATCH"))
}

fn coalesce_batches_unlocked(
    upload: Option<(u64, super::Stream, Vec<super::texture::Staging>)>,
    first_batch: (u64, Vec<u64>, Vec<Vec<u128>>, Owed),
    extras: Vec<(u64, Vec<u64>, Vec<Vec<u128>>, Owed)>,
    total_words: usize,
) -> (u64, Vec<u64>, Vec<Vec<u128>>, Owed) {
    let (mut seq, mut words, mut keep_bytes, mut owed) = match upload {
        Some((up_seq, mut stream, staging)) => {
            let up = stream.sealed();
            let (b_seq, b_words, b_keep, mut b_owed) = first_batch;
            let mut combined = Vec::with_capacity(total_words);
            combined.extend_from_slice(up);
            combined.extend_from_slice(&b_words);
            b_owed.staging.extend(staging);
            (up_seq.max(b_seq), combined, b_keep, b_owed)
        }
        None => {
            let (b_seq, mut b_words, b_keep, b_owed) = first_batch;
            if total_words > b_words.len() {
                b_words.reserve_exact(total_words - b_words.len());
            }
            (b_seq, b_words, b_keep, b_owed)
        }
    };
    for (next_seq, next_words, next_keep, next_owed) in extras {
        seq = seq.max(next_seq);
        words.push(super::answers::between());
        words.extend_from_slice(&next_words);
        keep_bytes.extend(next_keep);
        owed.writes.extend(next_owed.writes);
        owed.signals.extend(next_owed.signals);
        owed.pending_ids.extend(next_owed.pending_ids);
        owed.segments.extend(next_owed.segments);
        owed.pins.extend_from(next_owed.pins);
        owed.staging.extend(next_owed.staging);
        owed.widened = [0, 1].map(|k| owed.widened[k] + next_owed.widened[k]);
    }
    (seq, words, keep_bytes, owed)
}

/// Since when what a batch says for `WINMAC_M4_VIS_ALIAS=3` is known to be right (`super::given`), with the words of `list` behind what
/// it had, of which that was `since`. `moved`: they are the ones with other addresses (`Stream::resolved`), and say nothing for it any
/// more, or nothing clashed since the start.
fn near_after(since: Option<u64>, list: &super::Stream, moved: bool) -> Option<u64> {
    if moved { since } else { since.into_iter().chain(list.near_stands()).min() }
}

/// `WINMAC_WIRE_GUARD`: what the wires kept so far read is noted at the end of `words`, behind all that draws them, so before the title is
/// told that it is done ([`super::wire_overlay::note`]). `behind`: there are commands ahead of it. Whether there was anything to note.
fn note_wires(words: &mut Vec<u64>, near_since: &mut Option<u64>, behind: bool) -> bool {
    let Some(mut notes) = super::wire_overlay::note() else { return false };
    if behind {
        words.push(super::Stream::border(near_since));
    }
    words.extend_from_slice(notes.sealed());
    *near_since = (*near_since).into_iter().chain(notes.near_since()).min();
    true
}

fn pump_with_prefix(s: &mut State, mut prefix: Option<SubmitJob>) -> u32 {
    if super::metal().is_none() {
        return 0;
    }
    let opt = super::texture::city_upload_opt();
    let stage_opt = opt && !stream_chunks_on();
    let gpu_busy = opt && gpu_is_busy();
    let merge_limit = if opt { max_merged_words() } else { DEFAULT_MAX_MERGED_WORDS };
    // Under `WINMAC_CITY_UPLOAD_OPT=1`, hold one outer `BUILDING.read()` across
    // all chunk resolutions AND `enqueue_submit(s)` so `unwrap_deferred`
    // + `serial_for_token` capture a token >= every resolved batch's `seq` without
    // taking recursive `RwLock::read()` locks.
    let _building_outer = opt.then(|| super::memory::BUILDING.read().unwrap_or_else(|e| e.into_inner()));
    let _wrap_cache_outer = (opt && super::memory::pump_wrap_cache()).then(super::memory::WrapCacheGuard::enter);
    if !stage_opt
        && let Some(job) = prefix.take()
    {
        enqueue_submit(job);
    }
    let staged: std::cell::RefCell<Vec<SubmitJob>> =
        std::cell::RefCell::new(if stage_opt { prefix.into_iter().collect() } else { Vec::new() });
    let flushed_wakeup = std::cell::Cell::new(false);

    let State { held, .. } = s;
    let fence = |f: usize| pending_fence_value(f);
    let submit_chunk = |items: Vec<(Arc<Segment>, bool)>| {
        let mut batch_words: Vec<u64> = if prealloc_batch() {
            let est: usize = items.iter().map(|(seg, _)| seg.stream.words().len()).sum();
            Vec::with_capacity(est + items.len() * 8)
        } else {
            Vec::new()
        };
        let mut keep_bytes: Vec<Vec<u128>> = Vec::new();
        let mut o = Owed::default();
        let mut any_commands = false;
        let mut pending_barrier = false;
        let mut open = super::answers::Open::default();
        // `WINMAC_M4_VIS_ALIAS=2`: since when what is said of the barriers in `batch_words` is right.
        let mut narrow_since: Option<u64> = None;
        // `WINMAC_M4_VIS_ALIAS=3`: the same of what its words say for that (`super::given`).
        // (From here on, whatever they say: `answers::between` says it as well.)
        let mut near_since: Option<u64> = super::given::on().then(super::given::changed);
        let watched = super::given::watch_due();
        // Hold `BUILDING.read()` across `move_epoch` / address resolution AND
        // `enqueue_submit` so any concurrent `unwrap_deferred` (which takes
        // `BUILDING.write()` before sampling `pending_token()`) is guaranteed to
        // capture a token >= this batch's `seq`.
        let _building = (!opt).then(|| super::memory::BUILDING.read().unwrap_or_else(|e| e.into_inner()));
        // `WINMAC_METAL_PUMP_WRAP_CACHE`; dropped before `_building`.
        let _wrap_cache = (!opt && super::memory::pump_wrap_cache()).then(super::memory::WrapCacheGuard::enter);
        for (segment, need_barrier) in items {
            o.writes.extend_from_slice(&segment.after);
            super::wire_overlay::submitted(&segment.wire_captures);
            let has_commands = !segment.stream.is_empty();
            if need_barrier && open.free_all() {
                batch_words.push(super::answers::between());
            }
            if step_barrier(any_commands, &mut pending_barrier, need_barrier, has_commands) {
                batch_words.push(super::Stream::border(&mut near_since));
            }
            let mut from = batch_words.len();
            let mut from_kept = false;
            if has_commands {
                // Depth/stencil textures with compute-writable twins: bring the side
                // this segment's first use needs up to date in submission order.
                let mut prelude = super::Stream::default();
                for u in &segment.twin_uses {
                    let Some(newer) = u.depth.twin_newer() else { continue };
                    let (to_depth, after) =
                        crate::list::metal::twin_submitted(u.first, u.late, u.last, newer.load(Ordering::Relaxed));
                    newer.store(after, Ordering::Relaxed);
                    if let Some(to_depth) = to_depth {
                        u.depth.record_twin_sync(to_depth, &mut prelude);
                    }
                }
                if !prelude.is_empty() {
                    batch_words.extend_from_slice(prelude.sealed());
                    near_since = near_since.into_iter().chain(prelude.near_since()).min();
                }
                // The title addresses it names, where they are mapped now;
                // skip re-resolution when no active mapping changed since recording
                // (segment.pins already holds every wrap resolved at recording time).
                let why = super::again::why(
                    (segment.move_epoch, segment.added_epoch),
                    (super::memory::move_epoch(), super::memory::added_epoch()),
                    segment.pins.had_miss,
                    segment.pins.own_miss,
                    crate::descriptor::metal::late_set(),
                );
                let resolved = if why == super::again::Why::Stands {
                    None
                } else {
                    let (res, resolved_pins) = super::memory::collecting(|| {
                        segment.stream.resolved(|va, len, root_view| {
                            if root_view { super::memory::resolve_root_view(va) } else { super::memory::resolve(va, len) }
                        })
                    });
                    o.pins.extend_from(resolved_pins);
                    res
                };
                super::again::note(why, &segment.stream, resolved.as_ref());
                segment.expand_rects();
                from = batch_words.len();
                if let Some((w, b)) = resolved {
                    batch_words.extend_from_slice(&w);
                    keep_bytes.push(b);
                    from_kept = true;
                } else {
                    batch_words.extend_from_slice(segment.stream.words());
                }
                any_commands = true;
            }
            open.place(&segment.stream, &mut batch_words, from, crate::list::metal::named_bytes);
            narrow_since = narrow_since.into_iter().chain(segment.stream.narrow_since()).min();
            near_since = near_after(near_since, &segment.stream, from_kept);
            if watched {
                let resolved = if from_kept { keep_bytes.last().map(|b| &b[..]) } else { None };
                super::given::watch_arguments(segment.stream.addresses(resolved));
            }
            // `WINMAC_WIRE_OVERLAY`: the wires kept so far, drawn over the output of the upscale this segment
            // ends with.
            if segment.wire_replay.is_some() {
                any_commands |= note_wires(&mut batch_words, &mut near_since, any_commands);
            }
            if let Some(target) = segment.wire_replay
                && let Some(mut overlay) = super::wire_overlay::replay(&super::wire_overlay::take(), &target)
            {
                let (resolved, pins) = super::memory::collecting(|| {
                    overlay.resolved(|va, len, root_view| {
                        if root_view { super::memory::resolve_root_view(va) } else { super::memory::resolve(va, len) }
                    })
                });
                o.pins.extend_from(pins);
                if any_commands {
                    batch_words.push(super::Stream::border(&mut near_since));
                }
                if let Some((w, b)) = resolved {
                    batch_words.extend_from_slice(&w);
                    keep_bytes.push(b);
                } else {
                    batch_words.extend_from_slice(overlay.sealed());
                    near_since = near_since.into_iter().chain(overlay.near_since()).min();
                    keep_bytes.push(overlay.into_bytes());
                }
                any_commands = true;
            }
            o.segments.push(segment);
        }
        note_wires(&mut batch_words, &mut near_since, any_commands);
        // Every address in the words has been looked up by now. If that, or a list recorded meanwhile, gave some memory a second
        // one, what was found before does not count.
        if narrow_since.is_some_and(|since| since != super::one_address::changed()) {
            super::one_address::widen(&mut batch_words);
            super::one_address::count_widened();
        }
        super::given::submission(&mut batch_words, near_since);
        o.widened = super::given::widened_here();
        #[cfg(test)]
        PUT_TOGETHER.with_borrow_mut(|all| all.push(batch_words.clone()));
        if !o.writes.is_empty() {
            let pid = record_pending(o.writes.clone(), Vec::new());
            o.pending_ids.push(pid);
        }
        let has_words = !batch_words.is_empty();
        let job = SubmitJob::Batch { seq: 0, words: batch_words, keep_bytes, owed: o };
        if stage_opt {
            let mut q = staged.borrow_mut();
            q.push(job);
            if !gpu_busy && !flushed_wakeup.get() && has_words {
                flushed_wakeup.set(true);
                enqueue_submits(std::mem::take(&mut *q));
            }
        } else {
            if opt && has_words {
                flushed_wakeup.set(true);
            }
            enqueue_submit(job);
        }
    };
    // Stream large batches as reasonably-sized command buffers: first chunk
    // smaller when the GPU is idle so it wakes up in < 0.7 ms while
    // `winmac metal submit` encodes the rest in parallel, without over-splitting
    // into tiny CBs when the GPU is already busy.
    let submit_batch = |items: Vec<(Arc<Segment>, bool)>| {
        let mut chunk: Vec<(Arc<Segment>, bool)> = Vec::new();
        let mut non_empty = 0usize;
        let mut words = 0usize;
        let mut first = !flushed_wakeup.get();
        for (seg, barrier) in items {
            let w = seg.stream.words().len();
            let (max_segs, max_words) = batch_chunk_limits(opt, merge_limit, first, gpu_busy);
            if w > 0 && non_empty > 0 && (non_empty >= max_segs || words + w > max_words) {
                submit_chunk(std::mem::take(&mut chunk));
                non_empty = 0;
                words = 0;
                first = false;
            }
            if w > 0 {
                non_empty += 1;
                words += w;
            }
            chunk.push((seg, barrier));
        }
        if !chunk.is_empty() {
            submit_chunk(chunk);
        }
    };
    let mut run = |_queue: usize, segments: Vec<Arc<Segment>>| {
        submit_batch(segments.into_iter().map(|s| (s, false)).collect());
    };
    let mut run_joined = |_queue: Option<usize>, segments: Vec<(Arc<Segment>, bool)>| {
        submit_batch(segments);
    };
    let leaves = |s: &Arc<Segment>, wait: &crate::hold::ValueWait| -> Option<Option<bool>> {
        let &(at, what, bytes) = s.after.iter().rev().find(|&&(at, _, n)| wait.reads(at, n as u64))?;
        Some(match what {
            Written::Value(v) if at == wait.address && bytes >= usize::from(wait.bytes) => wait.holds_for(v),
            _ => None,
        })
    };
    let cap = crate::hold::joined::cap();
    let can_join = |piece: &[(Arc<Segment>, bool)], _next: &Arc<Segment>| piece.len() < cap;
    let mut signal = |f: usize, value: u64| {
        let pending_id = record_pending(Vec::new(), vec![(f, value)]);
        let job = SubmitJob::Signal { fence: f, value, pending_id };
        if stage_opt {
            staged.borrow_mut().push(job);
        } else {
            enqueue_submit(job);
        }
    };
    // Bottom-of-pipe writes come only from finished serials: test again
    // after paying them.
    let mut finished = |_: &[crate::hold::ValueWait], _: &[&Arc<Segment>]| false;
    let pumped = held.pump(&mut World {
        read: &read,
        fence: &fence,
        run: &mut run,
        signal: &mut signal,
        owed: &mut finished,
        ahead: false,
        met_ahead: &|_| false,
        joining: Some(crate::hold::Joining {
            leaves: &leaves,
            pending_leaves: Some(&pending_leaves_check),
            can_join: &can_join,
            run: &mut run_joined,
        }),
    });
    if stage_opt {
        let remaining = staged.into_inner();
        if !remaining.is_empty() {
            enqueue_submits(remaining);
        }
    }
    drop(_wrap_cache_outer);
    drop(_building_outer);
    let holding = !held.is_empty();
    let changed = holding != HOLDING.swap(holding, Ordering::Relaxed);
    if changed && submit_trace::on() {
        submit_trace::note(submit_trace::now(), Stage::Held, 0, u64::from(holding), 0);
    }
    if changed && holding && held_poll() {
        OWING.notify_one();
    }
    if (pumped.borders | pumped.barriers) != 0 {
        note_borders(pumped.borders, pumped.barriers);
    }
    pumped.pieces
}

/// `WINMAC_ECL_BARRIER=1`: [`crate::hold::Pumped::borders`] and [`crate::hold::Pumped::barriers`] of the run.
static BORDERS: AtomicU64 = AtomicU64::new(0);
static BORDER_BARRIERS: AtomicU64 = AtomicU64::new(0);

/// The first barriers are told at once, then each time their number has doubled: a run that ends early never comes to its line.
fn note_borders(borders: u32, barriers: u32) {
    BORDERS.fetch_add(borders.into(), Ordering::Relaxed);
    if barriers != 0 {
        let before = BORDER_BARRIERS.fetch_add(barriers.into(), Ordering::Relaxed);
        let n = before + u64::from(barriers);
        if before == 0 || n.ilog2() != before.ilog2() {
            tracing::info!(
                n,
                frame = crate::frame::current(),
                "ecl barrier: put between two ExecuteCommandLists of a held queue (WINMAC_ECL_BARRIER)"
            );
        }
    }
}

/// What the switches for indirect calls' counts came to, every 30 seconds, also when it is nothing: `WINMAC_ECL_BARRIER=1`,
/// `WINMAC_IND_ZEROS=1`, and with either the calls left out because their pipeline was still being made (a compute call left
/// out leaves the counts it would have written as they were). None without them.
pub(crate) fn counts_lines(now: std::time::Instant) -> Vec<String> {
    /// When the last lines were, and what they told.
    static TOLD: Mutex<Option<(std::time::Instant, [u64; 4])>> = Mutex::new(None);
    let (barrier, zeros) = (crate::hold::borders(), crate::list::metal::ind_zeros());
    if !barrier && !zeros {
        return Vec::new();
    }
    let ([anew, to_zeros], [compute, graphics]) = (super::stream::counts_again(), crate::pipeline::left_out());
    let all = [BORDER_BARRIERS.load(Ordering::Relaxed), to_zeros, compute, graphics];
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let (since, before) = *told.get_or_insert((now, [0; 4]));
    let s = now.saturating_duration_since(since).as_secs();
    if s < 30 {
        return Vec::new();
    }
    *told = Some((now, all));
    let new: [u64; 4] = std::array::from_fn(|i| all[i] - before[i]);
    let mut lines = Vec::new();
    if barrier {
        lines.push(format!(
            "ecl barrier: {} barriers put between two ExecuteCommandLists in {s} s, {} since the start; {} began while their queue \
             still held work (WINMAC_ECL_BARRIER)",
            new[0],
            all[0],
            BORDERS.load(Ordering::Relaxed)
        ));
    }
    if zeros {
        lines.push(format!(
            "indirect counts: {} reads sent to zeros in {s} s, {} since the start, of {anew} looked up again at submission \
             (WINMAC_IND_ZEROS)",
            new[1], all[1]
        ));
    }
    lines.push(format!(
        "left out, pipeline still being made: {} compute calls and {} draws in {s} s, {} and {} since the start",
        new[2], new[3], all[2], all[3]
    ));
    lines
}

/// Adds `o` to what `serial` owes (after what it owes already).
fn owe(owed: &mut VecDeque<(u64, Owed)>, serial: u64, o: Owed) {
    match owed.back_mut() {
        Some((s, last)) if *s == serial => {
            last.writes.extend(o.writes);
            last.signals.extend(o.signals);
            last.pending_ids.extend(o.pending_ids);
            last.segments.extend(o.segments);
            last.pins.extend_from(o.pins);
            last.staging.extend(o.staging);
        }
        _ => owed.push_back((serial, o)),
    }
}

/// Holds the segments of `lists`, in order, behind their waits: how many there are.
fn hold_lists(s: &mut State, queue: This, lists: &[This]) -> u64 {
    let (mut count, mut answers) = (0, false);
    for &list in lists {
        for segment in crate::list::metal::segments(list) {
            count += 1;
            answers |= segment.stream.has_answer();
            let waits = segment.waits.clone();
            s.held.push(queue as usize, Item::Segment(segment, waits));
        }
    }
    // The lists of the title's next call may read them without a barrier.
    if answers {
        s.held.push(queue as usize, Item::Segment(Segment::end_of_call(), Vec::new()));
    }
    count
}

/// `ExecuteCommandLists` on queue `queue`: the lists' segments, held in
/// order behind their waits, then what may run.
pub(crate) fn execute(queue: This, lists: &[This]) {
    if crate::anti_lag::on() {
        crate::anti_lag::hands_over(lists.iter().map(|&l| crate::list::metal::newly_recorded(l)));
    }
    crate::thread_class::enter(crate::thread_class::Group::Queue);
    workers();
    if !exec_diag_on() {
        let mut steps = submit_trace::Steps::begin();
        // Notify `watch` of any title-memory pages shaders wrote via the page table
        // so tracked descriptor heaps and textures refresh before this submission.
        super::pages::drain_bitmap();
        steps.step();
        // What the title wrote into its heaps as bytes, before the lists that
        // index them run (as the D3D12 path syncs before each submission).
        crate::descriptor::sync_heaps();
        steps.step();
        crate::descriptor::metal::refresh_shadow_typed();
        steps.step();
        let pending_uploads = if super::texture::city_upload_opt() {
            prepare_upload_viewed()
        } else {
            upload_viewed();
            None
        };
        steps.step();
        complete();
        steps.step();
        let mut s = state_from(StateCaller::Execute);
        steps.step();
        // What this queue still holds is of an earlier call (`WINMAC_ECL_BARRIER=1`, `crate::hold::Item::Border`).
        if crate::hold::borders() && s.held.holds_work(queue as usize) {
            s.held.push(queue as usize, Item::Border);
        }
        hold_lists(&mut s, queue, lists);
        steps.step();
        pump_with_prefix(&mut s, pending_uploads);
        steps.step();
        drop(s);
        steps.executed(lists.len(), lists.iter().map(|&l| crate::list::metal::closed_at(l)));
        return;
    }
    let t_start = std::time::Instant::now();
    super::pages::drain_bitmap();
    let t1 = std::time::Instant::now();
    crate::descriptor::sync_heaps();
    let t2 = std::time::Instant::now();
    crate::descriptor::metal::refresh_shadow_typed();
    let t3 = std::time::Instant::now();
    let pending_uploads = if super::texture::city_upload_opt() {
        prepare_upload_viewed()
    } else {
        upload_viewed();
        None
    };
    let t4 = std::time::Instant::now();
    complete();
    let t5 = std::time::Instant::now();
    let mut s = state_from(StateCaller::Execute);
    let t6 = std::time::Instant::now();
    // What this queue still holds is of an earlier call (`WINMAC_ECL_BARRIER=1`, `crate::hold::Item::Border`).
    if crate::hold::borders() && s.held.holds_work(queue as usize) {
        s.held.push(queue as usize, Item::Border);
    }
    let seg_count = hold_lists(&mut s, queue, lists);
    let t7 = std::time::Instant::now();
    pump_with_prefix(&mut s, pending_uploads);
    let t8 = std::time::Instant::now();
    let total_ns = t8.duration_since(t_start).as_nanos() as u64;
    EXEC_DIAG.calls.fetch_add(1, Ordering::Relaxed);
    EXEC_DIAG.lists_sum.fetch_add(lists.len() as u64, Ordering::Relaxed);
    EXEC_DIAG.segs_sum.fetch_add(seg_count, Ordering::Relaxed);
    EXEC_DIAG.total_ns.fetch_add(total_ns, Ordering::Relaxed);
    EXEC_DIAG.max_ns.fetch_max(total_ns, Ordering::Relaxed);
    EXEC_DIAG.drain_ns.fetch_add(t1.duration_since(t_start).as_nanos() as u64, Ordering::Relaxed);
    EXEC_DIAG.sync_heaps_ns.fetch_add(t2.duration_since(t1).as_nanos() as u64, Ordering::Relaxed);
    EXEC_DIAG.shadow_ns.fetch_add(t3.duration_since(t2).as_nanos() as u64, Ordering::Relaxed);
    EXEC_DIAG.upload_ns.fetch_add(t4.duration_since(t3).as_nanos() as u64, Ordering::Relaxed);
    EXEC_DIAG.complete_ns.fetch_add(t5.duration_since(t4).as_nanos() as u64, Ordering::Relaxed);
    EXEC_DIAG.state_lock_ns.fetch_add(t6.duration_since(t5).as_nanos() as u64, Ordering::Relaxed);
    EXEC_DIAG.push_ns.fetch_add(t7.duration_since(t6).as_nanos() as u64, Ordering::Relaxed);
    EXEC_DIAG.pump_ns.fetch_add(t8.duration_since(t7).as_nanos() as u64, Ordering::Relaxed);
}

/// Whether the phases' times are kept
/// (`WINMAC_METAL_STATS`; the write watch's takes time their steps with it).
pub(crate) fn stats_timing_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WINMAC_METAL_STATS").is_some_and(|v| v != "0"))
}

/// CPU time in [`upload_viewed`] (ns).
static UPLOAD_NS: AtomicU64 = AtomicU64::new(0);
/// The same, never reset: for a long frame's line (`WINMAC_METAL_HITCH_MS`).
static UPLOAD_ALL_NS: AtomicU64 = AtomicU64::new(0);

/// [`UPLOAD_ALL_NS`].
pub(crate) fn upload_all_ns() -> u64 {
    UPLOAD_ALL_NS.load(Ordering::Relaxed)
}

/// The CPU time spent bringing viewed textures up to date since the last call.
pub(crate) fn take_upload_ns() -> u64 {
    UPLOAD_NS.swap(0, Ordering::Relaxed)
}

/// Once a frame, before the frame's first submission and outside the
/// queues' lock: the uploads the textures heaps view need, submitted first.
/// On later submissions in the same frame, also uploads any newly bound
/// untried CPU-fed textures so mid-frame `sync_heaps` does not leave them
/// blank for a frame.
fn prepare_upload_viewed() -> Option<SubmitJob> {
    let mut steps = submit_trace::Steps::begin();
    let frame = crate::frame::current();
    let full = {
        let mut s = state_from(StateCaller::PrepareUpload);
        if s.refreshed == frame {
            false
        } else {
            s.refreshed = frame;
            true
        }
    };
    if !full && !super::texture::has_untried() && !crate::descriptor::metal::has_late() && !crate::mips::has_ops() {
        return None;
    }
    super::metal()?;
    steps.step();
    let started = std::time::Instant::now();
    let mut uploads = super::Stream::default();
    let mut staging = if full {
        super::texture::refresh_viewed(frame, &mut uploads)
    } else {
        super::texture::refresh_untried(frame, &mut uploads)
    };
    steps.step();
    // `WINMAC_MIPS_ON_CARD`: the mip handles' uploads, card copies and exchanges, in the order queued; the
    // slots an exchange writes again take their entries late, below.
    if crate::mips::on() {
        staging.extend(super::mipcard::drain(&mut uploads));
    }
    steps.step();
    // `WINMAC_METAL_LATE_ENTRIES`: after the uploads, the entries of slots that waited for them.
    staging.extend(crate::descriptor::metal::take_late(&mut uploads));
    steps.step();
    steps.textures(full, frame);
    let elapsed = started.elapsed().as_nanos() as u64;
    UPLOAD_NS.fetch_add(elapsed, Ordering::Relaxed);
    UPLOAD_ALL_NS.fetch_add(elapsed, Ordering::Relaxed);
    if uploads.is_empty() {
        return None;
    }
    Some(SubmitJob::Uploads { seq: 0, stream: uploads, staging })
}

fn upload_viewed() {
    if let Some(job) = prepare_upload_viewed() {
        enqueue_submit(job);
    }
}

/// A queue's `Signal`: behind what the queue holds, else once what was
/// submitted has run.
pub(crate) fn signal(queue: This, fence: This, value: u64) {
    workers();
    complete();
    let mut s = state_from(StateCaller::Signal);
    if s.held.holds_work(queue as usize) {
        crate::fence::keep(fence);
        s.held.push(queue as usize, Item::Signal(fence as usize, value));
        pump(&mut s);
    } else {
        let pending_id = record_pending(Vec::new(), vec![(fence as usize, value)]);
        enqueue_submit(SubmitJob::Signal { fence: fence as usize, value, pending_id });
    }
}

/// A queue's fence `Wait`: the queue's later work waits for the value.
pub(crate) fn wait(queue: This, fence: This, value: u64) {
    if crate::fence::value(fence) >= value {
        return;
    }
    complete();
    let mut s = state_from(StateCaller::Wait);
    s.held.push(queue as usize, Item::FenceWait(fence as usize, value));
    pump(&mut s);
}

/// Runs what may run now (PresentX, a fence's CPU Signal).
pub(crate) fn run_ready() {
    complete();
    let mut s = state_from(StateCaller::RunReady);
    pump(&mut s);
}

/// [`run_ready`]'s pump unless another thread is at it (a title polling a fence).
pub(crate) fn run_ready_if_free() {
    if let Some(mut s) = try_state() {
        pump(&mut s);
    }
}

/// Tests: `segment` held on `queue` behind its waits, then a pump.
#[cfg(test)]
pub(crate) fn hold(queue: usize, segment: Arc<Segment>) {
    workers();
    let mut s = state();
    let waits = segment.waits.clone();
    s.held.push(queue, Item::Segment(segment, waits));
    pump(&mut s);
}

/// Tests: runs `f` while a thread pays, which is this one.
#[cfg(test)]
pub(crate) fn while_paying(f: impl FnOnce()) {
    let _turn = PAYING.lock().unwrap_or_else(|e| e.into_inner());
    f();
}

#[cfg(test)]
thread_local! {
    /// Tests: the words of the batches this thread has put together.
    static PUT_TOGETHER: std::cell::RefCell<Vec<Vec<u64>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Tests: the batches this thread has put together since it asked last.
#[cfg(test)]
pub(crate) fn put_together() -> Vec<Vec<u64>> {
    PUT_TOGETHER.take()
}

/// Tests: whether `queue` holds work.
#[cfg(test)]
pub(crate) fn holds(queue: usize) -> bool {
    state().held.holds_work(queue)
}

const DEFAULT_MAX_MERGED_WORDS: usize = 56_000;
const METAL4_OPT_MERGED_WORDS: usize = 192_000;
const MAX_ALLOWED_MERGED_WORDS: usize = 524_288;

/// Pure policy resolver for [`max_merged_words`] (`WINMAC_METAL4_MERGE_WORDS`, default OFF):
/// keeps Metal 3 and default runs at `56,000` words, while allowing Metal 4 (`WINMAC_METAL4=1`)
/// to coalesce back-to-back batches up to `192,000` words (`=1`/`on`/`true`) or an explicit word
/// budget clamped to `[56_000, 524_288]`, eliminating ~5 mid-frame CB splits/fence drains in city scenes.
fn merged_words_limit(metal4: bool, cfg: Option<&str>) -> usize {
    if !metal4 {
        return DEFAULT_MAX_MERGED_WORDS;
    }
    let Some(raw) = cfg.map(str::trim).filter(|s| !s.is_empty()) else {
        return DEFAULT_MAX_MERGED_WORDS;
    };
    if raw.eq_ignore_ascii_case("0") || raw.eq_ignore_ascii_case("off") || raw.eq_ignore_ascii_case("false") {
        return DEFAULT_MAX_MERGED_WORDS;
    }
    if raw.eq_ignore_ascii_case("1") || raw.eq_ignore_ascii_case("on") || raw.eq_ignore_ascii_case("true") {
        return METAL4_OPT_MERGED_WORDS;
    }
    match raw.parse::<usize>() {
        Ok(0) => DEFAULT_MAX_MERGED_WORDS,
        Ok(n) => n.clamp(DEFAULT_MAX_MERGED_WORDS, MAX_ALLOWED_MERGED_WORDS),
        Err(_) => DEFAULT_MAX_MERGED_WORDS,
    }
}

fn max_merged_words() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let metal4 = crate::switch::on("WINMAC_METAL4");
        let cfg = std::env::var("WINMAC_METAL4_MERGE_WORDS").ok();
        let limit = merged_words_limit(metal4, cfg.as_deref());
        if limit > DEFAULT_MAX_MERGED_WORDS {
            tracing::info!(
                max_words = limit,
                "WINMAC_METAL4_MERGE_WORDS: Metal 4 batch coalescing raised from {} to {} words",
                DEFAULT_MAX_MERGED_WORDS,
                limit
            );
        }
        limit
    })
}

/// Starts, once, the dedicated Metal submit worker and completion worker.
fn workers() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new().name("winmac metal submit".into()).spawn(|| {
            crate::thread_class::enter(crate::thread_class::Group::Submit);
            let Some(m) = super::metal() else { return };
            loop {
                let diag = submit_diag_on();
                let free = submit_trace::start();
                let taken;
                // When the latest of the jobs taken together joined the queue.
                let mut joined;
                let job = {
                    let mut q = SUBMIT.lock().unwrap_or_else(|e| e.into_inner());
                    if q.is_empty() {
                        let idle_start = diag.then(std::time::Instant::now);
                        while q.is_empty() {
                            q = SUBMIT_CV.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                        if let Some(t0) = idle_start {
                            let ns = t0.elapsed().as_nanos() as u64;
                            SUBMIT_DIAG.idle_waits.fetch_add(1, Ordering::Relaxed);
                            SUBMIT_DIAG.idle_ns.fetch_add(ns, Ordering::Relaxed);
                            SUBMIT_DIAG.idle_max_ns.fetch_max(ns, Ordering::Relaxed);
                        }
                    }
                    let first_q = q.pop_front().unwrap();
                    joined = first_q.enq_ns;
                    taken = submit_trace::start();
                    if diag {
                        let rem = q.len() as u64;
                        SUBMIT_DIAG.pop_jobs.fetch_add(1, Ordering::Relaxed);
                        if rem > 0 {
                            SUBMIT_DIAG.pop_backlog_hits.fetch_add(1, Ordering::Relaxed);
                        }
                        SUBMIT_DIAG.pop_max_depth.fetch_max(rem + 1, Ordering::Relaxed);
                        if first_q.enq_ns != 0 {
                            let lat = diag_now_ns().saturating_sub(first_q.enq_ns);
                            SUBMIT_DIAG.qlat_ns.fetch_add(lat, Ordering::Relaxed);
                            SUBMIT_DIAG.qlat_max_ns.fetch_max(lat, Ordering::Relaxed);
                        }
                    }
                    let first = first_q.job;
                    // `WINMAC_METAL_LATE_ENTRIES`: `execute` enqueues its batch right after
                    // its uploads: wait for it rather than commit the uploads alone.
                    if matches!(first, SubmitJob::Uploads { .. }) && q.is_empty() && crate::descriptor::metal::late_entries() {
                        let t_late = diag.then(std::time::Instant::now);
                        q = SUBMIT_CV.wait_timeout(q, Duration::from_millis(1)).unwrap_or_else(|e| e.into_inner()).0;
                        if let Some(t0) = t_late {
                            SUBMIT_DIAG.late_wait_ns.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
                        }
                    }
                    if let Some(most) = gather_most() {
                        let words = match &first {
                            SubmitJob::Batch { words, .. } => words.len(),
                            SubmitJob::Uploads { .. } if !q.is_empty() => 1,
                            _ => 0,
                        };
                        if words > 0 {
                            q = gather(q, &SUBMIT_CV, words, max_merged_words(), most, gather_signals(), || {
                                LAST_COMMITTED_SERIAL.load(Ordering::Relaxed).saturating_sub(m.completed()) >= gather_depth()
                            });
                        }
                    }
                    // Coalesce an Uploads job with an immediately-following non-empty Batch,
                    // and coalesce back-to-back queued non-empty Batches up to merge_limit so
                    // steady-state CB count stays low while an idle queue still commits immediately.
                    if prealloc_batch() {
                        let merge_limit = max_merged_words();
                        let mut deferred: Option<(
                            Option<(u64, super::Stream, Vec<super::texture::Staging>)>,
                            (u64, Vec<u64>, Vec<Vec<u128>>, Owed),
                            Vec<(u64, Vec<u64>, Vec<Vec<u128>>, Owed)>,
                            usize,
                        )> = None;
                        let passthrough = match first {
                            SubmitJob::Uploads { seq: up_seq, mut stream, staging }
                                if matches!(q.front().map(|x| &x.job), Some(SubmitJob::Batch { words, .. }) if !words.is_empty()) =>
                            {
                                let next_q = q.pop_front().unwrap();
                                joined = next_q.enq_ns;
                                if diag {
                                    SUBMIT_DIAG.coalesced_uploads.fetch_add(1, Ordering::Relaxed);
                                    SUBMIT_DIAG.pop_jobs.fetch_add(1, Ordering::Relaxed);
                                    if next_q.enq_ns != 0 {
                                        let lat = diag_now_ns().saturating_sub(next_q.enq_ns);
                                        SUBMIT_DIAG.qlat_ns.fetch_add(lat, Ordering::Relaxed);
                                        SUBMIT_DIAG.qlat_max_ns.fetch_max(lat, Ordering::Relaxed);
                                    }
                                }
                                let SubmitJob::Batch { seq: b_seq, words, keep_bytes, owed } = next_q.job else {
                                    unreachable!()
                                };
                                let mut summe = stream.sealed().len() + words.len();
                                let mut extras = Vec::new();
                                while matches!(
                                    q.front().map(|x| &x.job),
                                    Some(SubmitJob::Batch { words: next, .. })
                                        if !next.is_empty() && summe + next.len() <= merge_limit
                                ) {
                                    let extra_q = q.pop_front().unwrap();
                                    joined = extra_q.enq_ns;
                                    if diag {
                                        SUBMIT_DIAG.coalesced_batches.fetch_add(1, Ordering::Relaxed);
                                        SUBMIT_DIAG.pop_jobs.fetch_add(1, Ordering::Relaxed);
                                        if extra_q.enq_ns != 0 {
                                            let lat = diag_now_ns().saturating_sub(extra_q.enq_ns);
                                            SUBMIT_DIAG.qlat_ns.fetch_add(lat, Ordering::Relaxed);
                                            SUBMIT_DIAG.qlat_max_ns.fetch_max(lat, Ordering::Relaxed);
                                        }
                                    }
                                    let SubmitJob::Batch { seq: next_seq, words: next_words, keep_bytes: next_keep, owed: next_owed } =
                                        extra_q.job
                                    else {
                                        unreachable!()
                                    };
                                    summe += 1 + next_words.len();
                                    extras.push((next_seq, next_words, next_keep, next_owed));
                                }
                                deferred = Some((Some((up_seq, stream, staging)), (b_seq, words, keep_bytes, owed), extras, summe));
                                None
                            }
                            SubmitJob::Batch { seq: b_seq, words, keep_bytes, owed } if !words.is_empty() => {
                                let mut summe = words.len();
                                let mut extras = Vec::new();
                                while matches!(
                                    q.front().map(|x| &x.job),
                                    Some(SubmitJob::Batch { words: next, .. })
                                        if !next.is_empty() && summe + next.len() <= merge_limit
                                ) {
                                    let extra_q = q.pop_front().unwrap();
                                    joined = extra_q.enq_ns;
                                    if diag {
                                        SUBMIT_DIAG.coalesced_batches.fetch_add(1, Ordering::Relaxed);
                                        SUBMIT_DIAG.pop_jobs.fetch_add(1, Ordering::Relaxed);
                                        if extra_q.enq_ns != 0 {
                                            let lat = diag_now_ns().saturating_sub(extra_q.enq_ns);
                                            SUBMIT_DIAG.qlat_ns.fetch_add(lat, Ordering::Relaxed);
                                            SUBMIT_DIAG.qlat_max_ns.fetch_max(lat, Ordering::Relaxed);
                                        }
                                    }
                                    let SubmitJob::Batch { seq: next_seq, words: next_words, keep_bytes: next_keep, owed: next_owed } =
                                        extra_q.job
                                    else {
                                        unreachable!()
                                    };
                                    summe += 1 + next_words.len();
                                    extras.push((next_seq, next_words, next_keep, next_owed));
                                }
                                deferred = Some((None, (b_seq, words, keep_bytes, owed), extras, summe));
                                None
                            }
                            other => Some(other),
                        };
                        drop(q);
                        if let Some((upload, first_batch, extras, total_words)) = deferred {
                            let (seq, words, keep_bytes, owed) =
                                coalesce_batches_unlocked(upload, first_batch, extras, total_words);
                            SubmitJob::Batch { seq, words, keep_bytes, owed }
                        } else {
                            passthrough.unwrap()
                        }
                    } else {
                        let mut job = match first {
                            SubmitJob::Uploads { seq: up_seq, mut stream, staging }
                                if matches!(q.front().map(|x| &x.job), Some(SubmitJob::Batch { words, .. }) if !words.is_empty()) =>
                            {
                                let next_q = q.pop_front().unwrap();
                                joined = next_q.enq_ns;
                                if diag {
                                    SUBMIT_DIAG.coalesced_uploads.fetch_add(1, Ordering::Relaxed);
                                    SUBMIT_DIAG.pop_jobs.fetch_add(1, Ordering::Relaxed);
                                    if next_q.enq_ns != 0 {
                                        let lat = diag_now_ns().saturating_sub(next_q.enq_ns);
                                        SUBMIT_DIAG.qlat_ns.fetch_add(lat, Ordering::Relaxed);
                                        SUBMIT_DIAG.qlat_max_ns.fetch_max(lat, Ordering::Relaxed);
                                    }
                                }
                                let SubmitJob::Batch { seq: b_seq, words, keep_bytes, mut owed } = next_q.job else {
                                    unreachable!()
                                };
                                let up = stream.sealed();
                                let mut combined = Vec::with_capacity(up.len() + words.len());
                                combined.extend_from_slice(up);
                                combined.extend_from_slice(&words);
                                owed.staging.extend(staging);
                                SubmitJob::Batch { seq: up_seq.max(b_seq), words: combined, keep_bytes, owed }
                            }
                            other => other,
                        };
                        if let SubmitJob::Batch { ref mut seq, ref mut words, ref mut keep_bytes, ref mut owed } = job
                            && !words.is_empty()
                        {
                            let merge_limit = max_merged_words();
                            while matches!(
                                q.front().map(|x| &x.job),
                                Some(SubmitJob::Batch { words: next, .. })
                                    if !next.is_empty() && words.len() + next.len() <= merge_limit
                            ) {
                                let next_q = q.pop_front().unwrap();
                                joined = next_q.enq_ns;
                                if diag {
                                    SUBMIT_DIAG.coalesced_batches.fetch_add(1, Ordering::Relaxed);
                                    SUBMIT_DIAG.pop_jobs.fetch_add(1, Ordering::Relaxed);
                                    if next_q.enq_ns != 0 {
                                        let lat = diag_now_ns().saturating_sub(next_q.enq_ns);
                                        SUBMIT_DIAG.qlat_ns.fetch_add(lat, Ordering::Relaxed);
                                        SUBMIT_DIAG.qlat_max_ns.fetch_max(lat, Ordering::Relaxed);
                                    }
                                }
                                let SubmitJob::Batch { seq: next_seq, words: next_words, keep_bytes: next_keep, owed: next_owed } =
                                    next_q.job
                                else {
                                    unreachable!()
                                };
                                *seq = (*seq).max(next_seq);
                                words.push(super::answers::between());
                                words.extend_from_slice(&next_words);
                                keep_bytes.extend(next_keep);
                                owed.writes.extend(next_owed.writes);
                                owed.signals.extend(next_owed.signals);
                                owed.pending_ids.extend(next_owed.pending_ids);
                                owed.segments.extend(next_owed.segments);
                                owed.pins.extend_from(next_owed.pins);
                                owed.staging.extend(next_owed.staging);
                                owed.widened = [0, 1].map(|k| owed.widened[k] + next_owed.widened[k]);
                            }
                        }
                        job
                    }
                };
                let job_kind: u8 = match &job {
                    SubmitJob::Batch { .. } => 0,
                    SubmitJob::Uploads { .. } => 1,
                    SubmitJob::Signal { .. } => 2,
                    SubmitJob::Present { .. } => 3,
                    SubmitJob::Sync(_) => 4,
                };
                if free != 0 {
                    let times = submit_trace::pair(taken - free, submit_trace::now() - taken);
                    submit_trace::note(taken, Stage::Taken, job_kind, job.told().1, times);
                }
                let busy_start = diag.then(std::time::Instant::now);
                match job {
                    SubmitJob::Batch { seq, mut words, keep_bytes, owed } => {
                        if words.is_empty() {
                            let (pay_now, last) = {
                                let turn = PAYING.try_lock();
                                let mut c = COMPLETION.lock().unwrap_or_else(|e| e.into_inner());
                                let last = c.last;
                                let p = if turn.is_ok() && can_pay_immediately(&c.owed, m.completed(), last) {
                                    Some(owed)
                                } else {
                                    owe(&mut c.owed, last, owed);
                                    OWING.notify_one();
                                    None
                                };
                                (p, last)
                            };
                            record_committed_token(seq, last);
                            if let Some(owed) = pay_now {
                                pay(owed);
                                let mut s = state_from(StateCaller::SubmitEmpty);
                                pump(&mut s);
                            }
                        } else {
                            before_submit(m);
                            let began = submit_trace::start();
                            super::given::start(&mut words);
                            let res = m.submit_words(&words, stood(joined));
                            if began != 0 {
                                let times = submit_trace::pair(submit_trace::now() - began, seq);
                                submit_trace::note(began, Stage::Submitted, 0, res.unwrap_or(0), times);
                            }
                            drop(keep_bytes);
                            let serial = match res {
                                Ok(serial) => {
                                    if sync() {
                                        m.wait(serial, Duration::from_secs(2));
                                    }
                                    Some(serial)
                                }
                                Err(bad) => {
                                    if STREAM_ERRORS.fetch_add(1, Ordering::Relaxed) == 0 {
                                        tracing::error!(word = bad, "metal: a recorded stream did not decode");
                                    }
                                    None
                                }
                            };
                            let mut owed = owed;
                            if super::recovery::on() {
                                owed.wanted = super::given::wanted(&words, owed.widened);
                            }
                            let s = {
                                let mut c = COMPLETION.lock().unwrap_or_else(|e| e.into_inner());
                                let s = match serial {
                                    Some(s) => {
                                        LAST_COMMITTED_SERIAL.fetch_max(s, Ordering::Relaxed);
                                        c.last = c.last.max(s);
                                        s
                                    }
                                    None => c.last,
                                };
                                owed.serial = s;
                                owe(&mut c.owed, s, owed);
                                OWING.notify_one();
                                s
                            };
                            record_committed_token(seq, s);
                        }
                    }
                    SubmitJob::Uploads { seq, mut stream, staging } => {
                        before_submit(m);
                        let began = submit_trace::start();
                        let res = m.submit_words(stream.sealed(), stood(joined));
                        if began != 0 {
                            let times = submit_trace::pair(submit_trace::now() - began, seq);
                            submit_trace::note(began, Stage::Submitted, 1, res.unwrap_or(0), times);
                        }
                        let s = {
                            let mut c = COMPLETION.lock().unwrap_or_else(|e| e.into_inner());
                            match res {
                                Ok(serial) => {
                                    LAST_COMMITTED_SERIAL.fetch_max(serial, Ordering::Relaxed);
                                    c.last = c.last.max(serial);
                                    owe(&mut c.owed, serial, Owed { staging, ..Default::default() });
                                    OWING.notify_one();
                                    serial
                                }
                                Err(_) => c.last,
                            }
                        };
                        record_committed_token(seq, s);
                    }
                    SubmitJob::Signal { fence, value, pending_id } => {
                        let immediate = {
                            let turn = PAYING.try_lock();
                            let mut c = COMPLETION.lock().unwrap_or_else(|e| e.into_inner());
                            if turn.is_ok() && can_pay_immediately(&c.owed, m.completed(), c.last) {
                                true
                            } else {
                                let last = c.last;
                                owe(
                                    &mut c.owed,
                                    last,
                                    Owed {
                                        signals: vec![(fence, value)],
                                        pending_ids: vec![pending_id],
                                        ..Default::default()
                                    },
                                );
                                OWING.notify_one();
                                false
                            }
                        };
                        if immediate {
                            crate::fence::set(fence as This, value);
                            finish_pending(&[pending_id]);
                        }
                    }
                    SubmitJob::Present { frame, size, texture, overlay, marks } => {
                        let began = submit_trace::start();
                        note_present_on_submit(frame);
                        let tex_h = texture.as_ref().map_or(0, |t| t.handle);
                        let ov_h = overlay.as_ref().map_or(0, |t| t.handle);
                        m.present(frame, size, tex_h, ov_h, marks);
                        if began != 0 {
                            submit_trace::note(began, Stage::Presented, 0, frame, submit_trace::now() - began);
                        }
                        drop(texture);
                        drop(overlay);
                        let mut pending = PENDING_PRESENTS.lock().unwrap_or_else(|e| e.into_inner());
                        *pending = pending.saturating_sub(1);
                        PRESENT_CV.notify_all();
                    }
                    SubmitJob::Sync(pair) => {
                        let (lock, cv) = &*pair;
                        let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
                        *done = true;
                        cv.notify_all();
                    }
                }
                if let Some(t0) = busy_start {
                    let ns = t0.elapsed().as_nanos() as u64;
                    SUBMIT_DIAG.busy_ns.fetch_add(ns, Ordering::Relaxed);
                    match job_kind {
                        0 => {
                            SUBMIT_DIAG.busy_batch_ns.fetch_add(ns, Ordering::Relaxed);
                            SUBMIT_DIAG.batch_count.fetch_add(1, Ordering::Relaxed);
                        }
                        1 => {
                            SUBMIT_DIAG.busy_uploads_ns.fetch_add(ns, Ordering::Relaxed);
                        }
                        2 => {
                            SUBMIT_DIAG.busy_signal_ns.fetch_add(ns, Ordering::Relaxed);
                        }
                        3 => {
                            SUBMIT_DIAG.busy_present_ns.fetch_add(ns, Ordering::Relaxed);
                            SUBMIT_DIAG.present_count.fetch_add(1, Ordering::Relaxed);
                        }
                        _ => {
                            SUBMIT_DIAG.busy_sync_ns.fetch_add(ns, Ordering::Relaxed);
                            SUBMIT_DIAG.sync_count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
        });
        let _ = std::thread::Builder::new().name("winmac metal completion".into()).spawn(|| {
            crate::thread_class::enter(crate::thread_class::Group::Completion);
            let Some(m) = super::metal() else { return };
            loop {
                let next = {
                    let mut c = COMPLETION.lock().unwrap_or_else(|e| e.into_inner());
                    while c.owed.is_empty() {
                        if !held_poll() {
                            c = OWING.wait_timeout(c, IDLE_POLL).unwrap_or_else(|e| e.into_inner()).0;
                            if c.owed.is_empty() {
                                drop(c);
                                let mut s = state_from(StateCaller::Completion);
                                if !s.held.is_empty() {
                                    // Held work whose waits a title store may meet.
                                    pump(&mut s);
                                }
                                c = COMPLETION.lock().unwrap_or_else(|e| e.into_inner());
                            }
                            continue;
                        }
                        let poll = if HOLDING.load(Ordering::Relaxed) { HELD_POLL } else { IDLE_POLL };
                        c = OWING.wait_timeout(c, poll).unwrap_or_else(|e| e.into_inner()).0;
                        if c.owed.is_empty() && HOLDING.load(Ordering::Relaxed) {
                            drop(c);
                            // Held work whose waits a title store may meet.
                            if let Some(mut s) = try_state() {
                                POLL_RUNS.fetch_add(u64::from(pump(&mut s)), Ordering::Relaxed);
                            }
                            c = COMPLETION.lock().unwrap_or_else(|e| e.into_inner());
                        }
                    }
                    c.owed.front().map_or(0, |(serial, _)| *serial)
                };
                m.wait(next, Duration::from_millis(100));
                let woke = submit_trace::start();
                gather_wake();
                if complete_in(PAYING.lock().unwrap_or_else(|e| e.into_inner())) {
                    let mut s = state_from(StateCaller::Completion);
                    pump(&mut s);
                    if woke != 0 {
                        submit_trace::note(woke, Stage::Paid, 0, next, submit_trace::now() - woke);
                    }
                }
            }
        });
    });
}

/// Carries a segment boundary's `need_barrier` across empty segments so a
/// barrier requested on an empty segment still fires before the next non-empty
/// segment in the same batch.
fn step_barrier(any_commands: bool, pending_barrier: &mut bool, need_barrier: bool, has_commands: bool) -> bool {
    if need_barrier {
        *pending_barrier = true;
    }
    if !has_commands {
        return false;
    }
    let emit = any_commands && *pending_barrier;
    *pending_barrier = false;
    emit
}

/// Empty batches and fence signals may pay immediately only once both the GPU
/// has reached `last` and no earlier serial's writes/signals are still queued
/// in `owed` waiting for the completion thread to pay them, and only when no
/// thread is paying ([`PAYING`]): what it pays has left `owed` already.
fn can_pay_immediately(owed: &VecDeque<(u64, Owed)>, completed: u64, last: u64) -> bool {
    owed.is_empty() && completed >= last
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list recorded before a clash of what its own copy writes takes what the batch says back to when it was recorded; not if it
    /// has other addresses now, and not one the clash has nothing to do with.
    #[test]
    fn a_batch_says_as_of_its_oldest_list_that_stands_where_it_was() {
        use super::super::{Stream, given};
        let _one = given::alone();
        let (a, span) = (0xa05_0000_0000u64, 0xa05_2000_0000u64);
        given::fresh(a, 0x1_0000);
        given::fresh(span, 0x1_0000);
        given::shown_twice(783, span, std::iter::once((a, 0x1_0000)));
        let copy = |at: u64| {
            let mut list = Stream::default();
            list.barrier_own();
            list.copy((1, 0), (2, 0), 0x100);
            list.fix_place_for(2, 3, 0x9000, 0x100, a + at, given::Use::To);
            list
        };
        let (its, beside, recorded) = (copy(0x100), copy(0x4000), given::changed());
        assert_eq!(near_after(None, &Stream::default(), false), None, "one that says nothing");
        given::mark(span + 0x100, 0x100, given::Use::Root);
        let now = given::changed();
        assert!(now > recorded && given::none());
        assert_eq!(near_after(Some(now), &its, false), Some(recorded));
        assert_eq!(near_after(Some(now), &its, true), Some(now));
        assert_eq!(near_after(Some(now), &beside, false), Some(now));
        assert_eq!(near_after(Some(recorded), &beside, false), Some(recorded), "an older one counts");
        given::shown_once(783);
    }

    #[test]
    fn empty_segment_carries_barrier_to_next_non_empty_segment() {
        let mut any_commands = false;
        let mut pending = false;

        // First non-empty segment: no prior commands -> no barrier emitted.
        assert!(!step_barrier(any_commands, &mut pending, true, true));
        any_commands = true;
        assert!(!pending);

        // Empty segment requests a barrier: nothing emitted yet, carried forward.
        assert!(!step_barrier(any_commands, &mut pending, true, false));
        assert!(pending);

        // Second empty segment without its own barrier keeps pending set.
        assert!(!step_barrier(any_commands, &mut pending, false, false));
        assert!(pending);

        // Next non-empty segment (even with need_barrier=false) emits the carried barrier.
        assert!(step_barrier(any_commands, &mut pending, false, true));
        assert!(!pending);

        // Following non-empty segment without a barrier emits none.
        assert!(!step_barrier(any_commands, &mut pending, false, true));
    }

    #[test]
    fn fifo_completion_waits_while_earlier_owed_entries_remain_unpaid() {
        let mut owed = VecDeque::new();
        assert!(can_pay_immediately(&owed, 5, 5));
        assert!(!can_pay_immediately(&owed, 4, 5));

        // Even once GPU completed >= last, queued unpaid writes/signals must go first.
        owe(&mut owed, 5, Owed { signals: vec![(1, 10)], ..Default::default() });
        assert!(!can_pay_immediately(&owed, 5, 5));
        assert!(!can_pay_immediately(&owed, 99, 5));

        owed.pop_front();
        assert!(can_pay_immediately(&owed, 5, 5));
    }

    #[test]
    fn event_refit_eliminates_periodic_sync_presents_after_layer_attach() {
        // Without a layer attached, present always syncs regardless of mode.
        assert!(super::super::should_sync_present(false, 1, false));
        assert!(super::super::should_sync_present(false, 1, true));
        // Legacy polling syncs on every multiple of REFIT (30).
        assert!(super::super::should_sync_present(true, 0, false));
        assert!(!super::super::should_sync_present(true, 1, false));
        assert!(super::super::should_sync_present(true, super::super::REFIT, false));
        // Event-driven refit never forces periodic sync stalls once the layer is attached.
        for f in 0..=120 {
            assert!(!super::super::should_sync_present(true, f, true), "frame {f}");
        }
    }

    fn queued(words: usize) -> QueuedSubmit {
        QueuedSubmit { enq_ns: 0, job: SubmitJob::Batch { seq: 0, words: vec![1; words], keep_bytes: Vec::new(), owed: Owed::default() } }
    }

    #[test]
    fn gather_is_off_unless_a_time_is_set() {
        for raw in [None, Some(""), Some("0"), Some("off"), Some("-5")] {
            assert_eq!(gather_limit(raw), None, "{raw:?}");
        }
        assert_eq!(gather_limit(Some("2000")), Some(Duration::from_micros(2000)));
        assert_eq!(gather_limit(Some(" 500 ")), Some(Duration::from_micros(500)));
        assert_eq!(gather_limit(Some("999999")), Some(Duration::from_micros(8000)));
    }

    #[test]
    fn gather_stops_at_every_job_that_no_batch_may_pass() {
        let mut q = VecDeque::new();
        assert_eq!(gather_room(10, &q, 100, false), Ok(()));
        q.push_back(queued(20));
        assert_eq!(gather_room(10, &q, 100, false), Ok(()));
        q.push_back(queued(80));
        assert_eq!(gather_room(10, &q, 100, false), Err(1));
        q.pop_back();
        q.push_back(QueuedSubmit { enq_ns: 0, job: SubmitJob::Signal { fence: 1, value: 2, pending_id: 3 } });
        assert_eq!(gather_room(10, &q, 100, false), Err(0));
        assert_eq!(gather_room(10, &q, 100, true), Ok(()));
        q.pop_back();
        q.push_back(queued(0)); // an empty batch only owes something
        assert_eq!(gather_room(10, &q, 100, false), Err(0));
        q.pop_back();
        q.push_back(QueuedSubmit { enq_ns: 0, job: SubmitJob::Present { frame: 1, size: None, texture: None, overlay: None, marks: 0 } });
        assert_eq!(gather_room(10, &q, 100, false), Err(0));
    }

    #[test]
    fn gather_waits_for_the_next_batch_and_no_longer_than_it_may() {
        let lock = Mutex::new(VecDeque::new());
        let cv = Condvar::new();
        let long = Duration::from_secs(5);
        // Nothing comes: it ends by time.
        let t0 = std::time::Instant::now();
        let q = gather(lock.lock().unwrap(), &cv, 10, 100, Duration::from_millis(20), true, || true);
        assert!(q.is_empty() && t0.elapsed() >= Duration::from_millis(20) && t0.elapsed() < long);
        drop(q);
        // The GPU has nothing before it: no wait at all.
        let t0 = std::time::Instant::now();
        drop(gather(lock.lock().unwrap(), &cv, 10, 100, long, false, || false));
        assert!(t0.elapsed() < Duration::from_secs(1));
        // Two batches come one after the other, then a signal ends it; the order stays.
        std::thread::scope(|s| {
            s.spawn(|| {
                for job in [
                    queued(20),
                    queued(30),
                    QueuedSubmit { enq_ns: 0, job: SubmitJob::Signal { fence: 1, value: 2, pending_id: 3 } },
                ] {
                    std::thread::sleep(Duration::from_millis(5));
                    lock.lock().unwrap().push_back(job);
                    cv.notify_one();
                }
            });
            let q = gather(lock.lock().unwrap(), &cv, 10, 100, long, false, || true);
            assert_eq!(q.len(), 3);
            assert!(matches!(&q[0].job, SubmitJob::Batch { words, .. } if words.len() == 20));
            assert!(matches!(&q[1].job, SubmitJob::Batch { words, .. } if words.len() == 30));
            assert!(matches!(&q[2].job, SubmitJob::Signal { .. }));
        });
        lock.lock().unwrap().clear();
        // The GPU catches up while it waits: a wake ends it.
        let deep = AtomicBool::new(true);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(10));
                deep.store(false, Ordering::Relaxed);
                drop(lock.lock().unwrap());
                cv.notify_one();
            });
            let t0 = std::time::Instant::now();
            assert!(gather(lock.lock().unwrap(), &cv, 10, 100, long, false, || deep.load(Ordering::Relaxed)).is_empty());
            assert!(t0.elapsed() < Duration::from_secs(4));
        });
    }

    #[test]
    fn gather_lets_signals_ride_with_the_batch_that_joins() {
        let signal = |fence, value| QueuedSubmit { enq_ns: 0, job: SubmitJob::Signal { fence, value, pending_id: value } };
        let kinds = |q: &VecDeque<QueuedSubmit>| -> Vec<char> {
            q.iter()
                .map(|x| match &x.job {
                    SubmitJob::Batch { .. } => 'b',
                    SubmitJob::Signal { .. } => 's',
                    _ => '?',
                })
                .collect()
        };
        // Two signals before the first batch, one before the second, one behind it with nothing to join.
        let mut q: VecDeque<_> = [signal(1, 5), signal(2, 6), queued(20), signal(1, 7), queued(30), signal(1, 8)].into();
        if let SubmitJob::Batch { owed, .. } = &mut q[2].job {
            owed.signals.push((9, 90));
            owed.pending_ids.push(90);
        }
        assert_eq!(gather_fold(10, &mut q, 100), 3);
        assert_eq!(kinds(&q), ['b', 'b', 's']);
        let SubmitJob::Batch { owed, .. } = &q[0].job else { unreachable!() };
        assert_eq!((&owed.signals[..], &owed.pending_ids[..]), (&[(1, 5), (2, 6), (9, 90)][..], &[5, 6, 90][..]));
        let SubmitJob::Batch { owed, .. } = &q[1].job else { unreachable!() };
        assert_eq!((&owed.signals[..], &owed.pending_ids[..]), (&[(1, 7)][..], &[7][..]));
        // A batch that does not fit keeps the signals before it where they are: they belong to what goes first.
        let mut q: VecDeque<_> = [queued(20), signal(1, 5), queued(80)].into();
        assert_eq!(gather_fold(10, &mut q, 100), 0);
        assert_eq!(kinds(&q), ['b', 's', 'b']);
        // Nor does one pass a present or an empty batch.
        let present = QueuedSubmit { enq_ns: 0, job: SubmitJob::Present { frame: 1, size: None, texture: None, overlay: None, marks: 0 } };
        let mut q: VecDeque<_> = [signal(1, 5), present, queued(20)].into();
        assert_eq!(gather_fold(10, &mut q, 100), 0);
        let mut q: VecDeque<_> = [signal(1, 5), queued(0), queued(20)].into();
        assert_eq!(gather_fold(10, &mut q, 100), 0);
        // While the GPU has nothing before it, everything stays as it is.
        let lock = Mutex::new(VecDeque::from([signal(1, 5), queued(20)]));
        let q = gather(lock.lock().unwrap(), &Condvar::new(), 10, 100, Duration::from_secs(5), true, || false);
        assert_eq!(kinds(&q), ['s', 'b']);
    }

    #[test]
    fn metal4_merge_words_stays_56k_by_default_and_on_metal3_but_scales_when_opted_in() {
        // Default OFF even when Metal 4 is active.
        assert_eq!(merged_words_limit(true, None), 56_000);
        assert_eq!(merged_words_limit(true, Some("")), 56_000);
        assert_eq!(merged_words_limit(true, Some("0")), 56_000);
        assert_eq!(merged_words_limit(true, Some("off")), 56_000);
        assert_eq!(merged_words_limit(true, Some("false")), 56_000);

        // Metal 3 always keeps the 56k limit regardless of WINMAC_METAL4_MERGE_WORDS.
        assert_eq!(merged_words_limit(false, Some("1")), 56_000);
        assert_eq!(merged_words_limit(false, Some("192000")), 56_000);

        // Metal 4 opt-in boolean aliases select 192,000 words.
        assert_eq!(merged_words_limit(true, Some("1")), 192_000);
        assert_eq!(merged_words_limit(true, Some("on")), 192_000);
        assert_eq!(merged_words_limit(true, Some("TRUE")), 192_000);

        // Explicit integer values clamp safely to [56_000, 524_288].
        assert_eq!(merged_words_limit(true, Some("192000")), 192_000);
        assert_eq!(merged_words_limit(true, Some("128000")), 128_000);
        assert_eq!(merged_words_limit(true, Some("16000")), 56_000);
        assert_eq!(merged_words_limit(true, Some("1000000")), 524_288);
        assert_eq!(merged_words_limit(true, Some("invalid")), 56_000);
    }

    #[test]
    fn city_upload_opt_scales_chunk_limits_only_when_opted_in_and_keeps_idle_wakeup() {
        // Default OFF (`city_opt = false`) keeps stock 20k/56k limits even under Metal 4 192k.
        assert_eq!(batch_chunk_limits(false, 192_000, true, false), (16, 20_000));
        assert_eq!(batch_chunk_limits(false, 192_000, true, true), (16, 20_000));
        assert_eq!(batch_chunk_limits(false, 192_000, false, true), (48, 56_000));

        // Metal 3 / default 56k merge limit keeps stock 20k/56k limits even with `city_opt = true`.
        assert_eq!(batch_chunk_limits(true, 56_000, true, true), (16, 20_000));
        assert_eq!(batch_chunk_limits(true, 56_000, false, true), (48, 56_000));

        // Metal 4 + `city_opt = true`: idle GPU keeps fast 20k first wake-up chunk, then scales to 192k.
        assert_eq!(batch_chunk_limits(true, 192_000, true, false), (16, 20_000));
        assert_eq!(batch_chunk_limits(true, 192_000, false, false), (192, 192_000));

        // Metal 4 + `city_opt = true` + busy GPU: scales immediately from the first chunk to (192, 192_000).
        assert_eq!(batch_chunk_limits(true, 192_000, true, true), (192, 192_000));
        assert_eq!(batch_chunk_limits(true, 192_000, false, true), (192, 192_000));
    }

    #[test]
    fn assign_submit_seq_sequences_uploads_and_batches_monotonically_and_skips_signals() {
        let base = ENQUEUED_SEQ.load(Ordering::Acquire);
        let mut jobs = vec![
            SubmitJob::Uploads { seq: 0, stream: super::super::Stream::default(), staging: Vec::new() },
            SubmitJob::Batch { seq: 0, words: vec![1, 2], keep_bytes: Vec::new(), owed: Owed::default() },
            SubmitJob::Signal { fence: 7, value: 42, pending_id: 99 },
            SubmitJob::Batch { seq: 0, words: vec![3], keep_bytes: Vec::new(), owed: Owed::default() },
        ];
        for job in &mut jobs {
            assign_submit_seq(job);
        }
        assert!(matches!(jobs[0], SubmitJob::Uploads { seq, .. } if seq == base + 1));
        assert!(matches!(jobs[1], SubmitJob::Batch { seq, .. } if seq == base + 2));
        assert!(matches!(jobs[2], SubmitJob::Signal { fence: 7, value: 42, pending_id: 99 }));
        assert!(matches!(jobs[3], SubmitJob::Batch { seq, .. } if seq == base + 3));
    }

    #[test]
    fn async_reap_fifo_preserves_every_frame_and_serial_in_order() {
        let mut q = VecDeque::new();
        let mut batch = Vec::new();
        for &(f, s) in &[(14, 100), (15, 108), (16, 115), (30, 240)] {
            push_reap_fifo(&mut q, f, s);
        }
        drain_reap_fifo(&mut q, &mut batch);
        assert!(q.is_empty());
        assert_eq!(batch, vec![(14, 100), (15, 108), (16, 115), (30, 240)]);
    }

    #[test]
    fn coalesced_batches_unlocked_matches_legacy_word_sequence_and_limits() {
        // For a library that asks for no marks.
        let _off = super::super::answers::Forced::new(false);
        let make_stream = || {
            let mut s = super::super::Stream::default();
            s.barrier();
            s.stencil_ref(1, 2);
            s
        };
        // Legacy simulation with exact `words.len() + next.len() <= limit` and `BARRIER_WORD` between batches.
        let run_legacy = |upload_words: &[u64], batches: &[Vec<u64>], limit: usize| -> (Vec<u64>, usize) {
            let mut out = Vec::from(upload_words);
            out.extend_from_slice(&batches[0]);
            let mut taken = 1;
            for b in &batches[1..] {
                if !b.is_empty() && out.len() + b.len() <= limit {
                    out.push(super::super::Stream::BARRIER_WORD);
                    out.extend_from_slice(b);
                    taken += 1;
                } else {
                    break;
                }
            }
            (out, taken)
        };

        let batches = vec![
            vec![10, 11, 12],
            vec![20, 21],
            vec![30, 31],
            vec![40],
        ];
        let mut up_stream = make_stream();
        let up_words = up_stream.sealed().to_vec();
        // Limit hits right on the boundary where the extra BARRIER_WORD matters!
        let limit = up_words.len() + 3 + 2 + 1 + 2 - 1;
        let (expected_words, expected_taken) = run_legacy(&up_words, &batches, limit);

        let mut summe = up_words.len() + batches[0].len();
        let mut extras = Vec::new();
        for (idx, b) in batches[1..].iter().enumerate() {
            if !b.is_empty() && summe + b.len() <= limit {
                summe += 1 + b.len();
                extras.push(((idx + 2) as u64, b.clone(), Vec::new(), Owed::default()));
            } else {
                break;
            }
        }
        assert_eq!(1 + extras.len(), expected_taken);
        let (seq, actual_words, _, _) = coalesce_batches_unlocked(
            Some((1, up_stream, Vec::new())),
            (1, batches[0].clone(), Vec::new(), Owed::default()),
            extras,
            summe,
        );
        assert_eq!(seq, expected_taken as u64);
        assert_eq!(actual_words, expected_words);
        assert_eq!(actual_words.len(), summe);
    }

    #[test]
    fn queue_diag_switches_default_off_and_preserve_flush_and_state_behavior() {
        assert!(!submit_diag_on());
        assert!(!present_wait_diag_on());
        assert!(!exec_diag_on());
        // `log_diag` is a clean no-op when all 3 switches are off.
        log_diag(60.0, 5.0);
        // `flush_submits_tagged` & `state_from` work cleanly without deadlocking.
        flush_submits_tagged(FlushCaller::SerialForToken);
        flush_submits_tagged(FlushCaller::SyncPresent);
        flush_submits_tagged(FlushCaller::Other);
        {
            let _g = state_from(StateCaller::Execute);
            assert!(try_state().is_none(), "try_state returns None while STATE is held");
        }
        assert!(try_state().is_some(), "try_state succeeds once STATE is released");
        // Verify zero diag counters touched when all switches are default 0.
        assert_eq!(STATE_DIAG.acquires[StateCaller::Execute as usize].load(Ordering::Relaxed), 0);
        assert_eq!(STATE_DIAG.try_misses.load(Ordering::Relaxed), 0);
    }
}
