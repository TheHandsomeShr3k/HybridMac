// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from WinMac v0.1.18's depth twin pool, 2026-12-26 (WinMac contributors).
use super::super::{governor, memory, room::Apart};
use super::*;

struct Retired {
    plane: Arc<MetalTexture>,
    /// Reuse waits for this many completed GPU frames after retirement.
    ready: u64,
}

static POOL: Mutex<Vec<Retired>> = Mutex::new(Vec::new());
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static SHARED: AtomicU64 = AtomicU64::new(0);
static DRAINED: AtomicU64 = AtomicU64::new(0);
const EMPTY: usize = 0;
const UNSUPPORTED: usize = 1;
const GPU_IN_FLIGHT: usize = 2;
const SHARED_OWNER: usize = 3;
const DESCRIPTOR_MISMATCH: usize = 4;
const RETIRE_LIMIT: usize = 5;
const NO_HEADROOM: usize = 6;
const UNKNOWN_SIZE: usize = 7;
const REASONS: usize = 8;
static REJECTED: [AtomicU64; REASONS] = [const { AtomicU64::new(0) }; REASONS];

fn reject(reason: usize) {
    REJECTED[reason].fetch_add(1, Ordering::Relaxed);
}

fn fits(count: usize, retained: u64, extra: u64, allowance: u64) -> bool {
    count < 8
        && extra != 0
        && retained
            .checked_add(extra)
            .is_some_and(|total| total <= allowance)
}

fn reusable(ready: u64, finished: u64, owners: usize) -> bool {
    finished >= ready && owners == 1
}

pub(super) fn retire(plane: Arc<MetalTexture>) {
    if Arc::strong_count(&plane) != 1 || plane.live_slots.load(Ordering::Acquire) != 0 {
        SHARED.fetch_add(1, Ordering::Relaxed);
        reject(SHARED_OWNER);
        return;
    }
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    let retained = pool.iter().map(|p| p.plane.est_bytes).sum();
    let allowance = governor::pool_allowance();
    if fits(pool.len(), retained, plane.est_bytes, allowance) {
        let ready = crate::frame::current().saturating_add(memory::GRAVE_FRAMES);
        pool.push(Retired { plane, ready });
    } else if pool.len() >= 8 {
        reject(RETIRE_LIMIT);
    } else if plane.est_bytes == 0 {
        reject(UNKNOWN_SIZE);
    } else {
        reject(NO_HEADROOM);
    }
}

// Only room::plane's private, single-sample colour planes enter the pool.
// Room policy is immutable during a run. A failed padded allocation is never pooled.
pub(super) fn take(a: &TextureArgs) -> Option<(Object, Option<Apart>, u64)> {
    if a.storage != 2 || a.depth != 1 {
        MISSES.fetch_add(1, Ordering::Relaxed);
        reject(UNSUPPORTED);
        return None;
    }
    let finished = memory::finished_frame();
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    let mut rejected = [0usize; REASONS];
    let pos = pool.iter().position(|p| {
        let t = &p.plane;
        // Segment-held Arcs cover recorded/in-flight commands; exclusive ownership also
        // rules out outstanding view users before the texture and its views are moved.
        let owners = Arc::strong_count(&p.plane);
        if !reusable(p.ready, finished, owners) {
            let reason = if finished < p.ready {
                GPU_IN_FLIGHT
            } else {
                SHARED_OWNER
            };
            rejected[reason] += 1;
            return false;
        }
        let matches = a.samples == u64::from(t.samples)
            && a.kind == t.kind
            && a.format == t.format
            && a.usage == t.usage
            && a.width == u64::from(t.width)
            && a.height == u64::from(t.height)
            && a.layers == u64::from(t.depth_or_layers.max(1))
            && a.levels == u64::from(t.mips.max(1));
        if !matches {
            rejected[DESCRIPTOR_MISMATCH] += 1;
        }
        matches
    });
    let Some(pos) = pos else {
        MISSES.fetch_add(1, Ordering::Relaxed);
        if pool.is_empty() {
            reject(EMPTY);
        } else {
            for (reason, count) in rejected.into_iter().enumerate() {
                if count != 0 {
                    REJECTED[reason].fetch_add(count as u64, Ordering::Relaxed);
                }
            }
        }
        return None;
    };
    let retired = pool.swap_remove(pos);
    drop(pool);
    let mut plane = match Arc::try_unwrap(retired.plane) {
        Ok(plane) => plane,
        Err(plane) => {
            POOL.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(Retired {
                    plane,
                    ready: retired.ready,
                });
            MISSES.fetch_add(1, Ordering::Relaxed);
            reject(SHARED_OWNER);
            return None;
        }
    };
    let object = Object {
        handle: std::mem::take(&mut plane.handle),
        resource_id: plane.resource_id,
    };
    HITS.fetch_add(1, Ordering::Relaxed);
    Some((object, plane._apart.take(), plane.est_bytes))
}

pub(super) fn maintain(frame: u64) {
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    let bytes: u64 = pool.iter().map(|p| p.plane.est_bytes).sum();
    let drain = bytes > governor::pool_allowance();
    let retired = if drain {
        std::mem::take(&mut *pool)
    } else {
        Vec::new()
    };
    drop(pool);
    if drain {
        DRAINED.fetch_add(bytes, Ordering::Relaxed);
    }
    drop(retired);
    if frame.is_multiple_of(1800) {
        let reasons: [u64; REASONS] = std::array::from_fn(|i| REJECTED[i].load(Ordering::Relaxed));
        let system_pressure = match governor::system_pressure_level() {
            0 => "normal",
            1 => "warning",
            2 => "critical",
            _ => "unknown",
        };
        tracing::info!(
            hits = HITS.load(Ordering::Relaxed),
            misses = MISSES.load(Ordering::Relaxed),
            shared = SHARED.load(Ordering::Relaxed),
            drained_mib = DRAINED.load(Ordering::Relaxed) >> 20,
            retained_mib = if drain { 0 } else { bytes >> 20 },
            device_allocated_gib = governor::device_alloc_bytes() as f64 / (1u64 << 30) as f64,
            working_set_gib = governor::working_set_bytes() as f64 / (1u64 << 30) as f64,
            process_footprint_gib = governor::footprint_bytes() as f64 / (1u64 << 30) as f64,
            macos_memory_pressure = system_pressure,
            empty = reasons[EMPTY],
            unsupported = reasons[UNSUPPORTED],
            gpu_in_flight = reasons[GPU_IN_FLIGHT],
            shared_owner = reasons[SHARED_OWNER],
            descriptor_mismatch = reasons[DESCRIPTOR_MISMATCH],
            retire_limit = reasons[RETIRE_LIMIT],
            no_headroom = reasons[NO_HEADROOM],
            unknown_size = reasons[UNKNOWN_SIZE],
            "metal depth twin pool"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{fits, reusable};
    #[test]
    fn respects_headroom_count_and_unknown_sizes() {
        assert!(fits(7, 48, 16, 64));
        assert!(!fits(8, 48, 16, 64));
        assert!(!fits(1, 49, 16, 64));
        assert!(!fits(0, 0, 0, 64));
        assert!(!fits(0, 0, 1, 0));
    }

    #[test]
    fn reuse_waits_for_gpu_completion_and_exclusive_ownership() {
        assert!(!reusable(12, 11, 1));
        assert!(!reusable(12, 12, 2));
        assert!(reusable(12, 12, 1));
    }
}
