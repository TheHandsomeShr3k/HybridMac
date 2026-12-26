//! mac: title memory as Metal buffers, with no copy (`WINMAC_GPU=metal`).
//!
//! Each committed range of GPU-visible title memory is wrapped once as a
//! shared, untracked Metal buffer over the same pages
//! (`newBufferWithBytesNoCopy`), and stays resident. Metal refuses a wrap
//! over pages that are not committed (Wine maps them with no access), so a
//! wrap covers one commit: the title's `XMemVirtualAlloc` commits, our own
//! allocations the GPU reads, and mapped physical-page views. A wrap goes
//! before its memory is released or unmapped.
//!
//! The GPU address of title address `va` is its wrap's GPU address plus its
//! offset there ([`translate`]); a range that runs past its wrap's end has
//! no single GPU address, and is counted ([`crossings`]). Shaders that read
//! memory at addresses they compute find its wrap through the page table
//! (`super::pages`), which wraps enter as they come and go.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use super::Handle;

/// One wrapped range.
#[derive(Debug)]
pub(crate) struct Wrap {
    pub(crate) len: usize,
    pub(crate) handle: Handle,
    /// Byte offset of this wrap's start within `handle` (0 for standalone
    /// wraps, non-zero for mapped views backed by a physical-section buffer).
    pub(crate) base_offset: usize,
    pub(crate) gpu: u64,
    /// Its id in the page tables (none: they had no room).
    pub(crate) id: Option<u32>,
    /// Unique wrap instance id (used by `descriptor::metal::USES` and `TYPED`
    /// so unmapping one mapped view of a shared section invalidates only that
    /// view's heap slots and typed views).
    pub(crate) wrap_id: u64,
    /// True if this wrap owns `handle` and must bury it on unwrap; false for
    /// views/virtual spans sharing a `PhysicalHeap` backing buffer.
    pub(crate) owned: bool,
    /// True once `translate` or `span` handed out this wrap to GPU work.
    pub(crate) touched: AtomicBool,
    /// mac (`WINMAC_METAL_LAZY_RESIDENCY`): true while this wrap's buffer
    /// is not resident: a step of a large commit that nothing has used yet.
    pub(crate) lazy: AtomicBool,
    /// mac (`WINMAC_METAL_LAZY_MAT=1` / `WINMAC_METAL_ALIAS_MACH_VM=1`):
    /// on-demand `MTLBuffer` slot for a 32 MiB `LAZY_STEP` or lazy Mach-VM
    /// physical-section slice whose `newBufferWithBytesNoCopy:` call is
    /// deferred until first GPU lookup or page-table exposure.
    pub(crate) backing: Option<Arc<LazyBacking>>,
    /// One-shot flag avoiding repeated `ALIAS_POOL_CENSUS` locks on hot `find()`.
    pub(crate) census_gpu_noted: AtomicBool,
}

static NEXT_MACH_VM_ID: AtomicU64 = AtomicU64::new(1);

struct MachVmSlices {
    retired: bool,
    slots: Vec<Option<super::Wrapped>>,
}

/// Single-VM-object anonymous backing for `WINMAC_METAL_ALIAS_MACH_VM=1`.
///
/// Materializes `slice_bytes`-sized resident `MTLBuffer` slices on demand via
/// `newBufferWithBytesNoCopy:`. Every handle backed by this section holds an
/// `Arc<MachVmSection>` in [`MACH_VM_HANDLES`] and is removed ONLY after
/// `m.release(handle)` returns in `reap_grave`, guaranteeing `VirtualFree`
/// cannot run while the GPU or a pinned command list references the memory.
pub struct MachVmSection {
    id: u64,
    base: usize,
    len: usize,
    slice_bytes: usize,
    inner: Mutex<MachVmSlices>,
    #[cfg(test)]
    on_drop: Mutex<Option<Arc<AtomicBool>>>,
}

impl std::fmt::Debug for MachVmSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MachVmSection")
            .field("id", &self.id)
            .field("base", &format_args!("{:#x}", self.base))
            .field("len", &self.len)
            .field("slice_bytes", &self.slice_bytes)
            .finish()
    }
}

impl MachVmSection {
    pub(crate) fn new(base: usize, len: usize, slice_bytes: usize) -> Self {
        let count = len.div_ceil(slice_bytes);
        Self {
            id: NEXT_MACH_VM_ID.fetch_add(1, Ordering::Relaxed),
            base,
            len,
            slice_bytes,
            inner: Mutex::new(MachVmSlices {
                retired: false,
                slots: vec![None; count],
            }),
            #[cfg(test)]
            on_drop: Mutex::new(None),
        }
    }

    #[inline]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    #[inline]
    pub(crate) fn base(&self) -> usize {
        self.base
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn slice_bytes(&self) -> usize {
        self.slice_bytes
    }

    #[cfg(test)]
    pub(crate) fn set_on_drop_for_test(&self, flag: Arc<AtomicBool>) {
        *self.on_drop.lock().unwrap_or_else(|e| e.into_inner()) = Some(flag);
    }

    /// Returns the resident `MTLBuffer` backing slice `idx`, wrapping it on
    /// demand on first GPU touch and binding `Arc<MachVmSection>` to the new
    /// handle in [`MACH_VM_HANDLES`] before releasing the lock.
    pub(crate) fn materialize_slice(self: &Arc<Self>, idx: usize) -> Option<super::Wrapped> {
        let (made, created) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if idx >= inner.slots.len() {
                return None;
            }
            if let Some(w) = inner.slots[idx] {
                return Some(w);
            }
            if inner.retired {
                return None;
            }
            let off = idx * self.slice_bytes;
            let slice_len = self.slice_bytes.min(self.len - off);
            let m = super::metal()?;
            let w = wrap_writable(m, self.base + off, slice_len, false)?;
            register_mach_vm_handles(w.handle, vec![self.clone()]);
            inner.slots[idx] = Some(w);
            (w, true)
        };
        if created {
            alias_pool_census_note_slice_wrap(self.id);
        }
        Some(made)
    }

    /// Retires this section on `MetalPhysicalHeap::drop`: prevents future
    /// slice materializations and buries every materialized slice handle.
    /// `MACH_VM_HANDLES` keeps `self.base` alive until `m.release(handle)` runs.
    pub(crate) fn retire(&self) {
        let to_bury: Vec<Handle> = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.retired = true;
            inner.slots.iter_mut().filter_map(|s| s.take().map(|w| w.handle)).collect()
        };
        for h in to_bury {
            bury(h);
        }
    }
}

impl Drop for MachVmSection {
    fn drop(&mut self) {
        self.retire();
        #[cfg(test)]
        if let Some(flag) = self.on_drop.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            flag.store(true, Ordering::Release);
        }
        // SAFETY: final `Arc` dropped — `MetalPhysicalHeap` is gone and every
        // materialized slice/cross-slice/span handle has been released via
        // `m.release(handle)`.
        unsafe {
            windows_sys::Win32::System::Memory::VirtualFree(
                self.base as *mut _,
                0,
                windows_sys::Win32::System::Memory::MEM_RELEASE,
            );
        }
    }
}

/// Live `MTLBuffer` handles referencing one or more `MachVmSection`s.
/// Entries are removed ONLY immediately after `m.release(handle)` completes.
static MACH_VM_HANDLES: Mutex<Option<std::collections::HashMap<Handle, Vec<Arc<MachVmSection>>>>> =
    Mutex::new(None);

fn register_mach_vm_handles(handle: Handle, sections: Vec<Arc<MachVmSection>>) {
    if handle == 0 || sections.is_empty() {
        return;
    }
    let mut map = MACH_VM_HANDLES.lock().unwrap_or_else(|e| e.into_inner());
    map.get_or_insert_with(Default::default).insert(handle, sections);
}

fn release_mach_vm_handles(handle: Handle) {
    if handle == 0 {
        return;
    }
    let dropped = {
        let mut map = MACH_VM_HANDLES.lock().unwrap_or_else(|e| e.into_inner());
        map.as_mut().and_then(|m| m.remove(&handle))
    };
    drop(dropped);
}

#[cfg(test)]
pub(crate) fn is_mach_vm_handle_held_for_test(handle: Handle) -> bool {
    let map = MACH_VM_HANDLES.lock().unwrap_or_else(|e| e.into_inner());
    map.as_ref().is_some_and(|m| m.contains_key(&handle))
}

#[cfg(test)]
pub(crate) fn grave_frames_for_test() -> u64 {
    GRAVE_FRAMES
}

#[derive(Debug)]
enum LazyKind {
    Step {
        va: usize,
        from_cold_reap: bool,
    },
    MachVmSingleSlice {
        section: Arc<MachVmSection>,
        slice_idx: usize,
        slice_off: usize,
    },
    MachVmCrossSlice {
        section: Arc<MachVmSection>,
        base_offset: usize,
    },
}

/// Shared on-demand `MTLBuffer` slot for a 32 MiB `LAZY_STEP` (`WINMAC_METAL_LAZY_MAT=1`)
/// or a lazy Mach-VM physical-section view (`WINMAC_METAL_ALIAS_MACH_VM=1`).
///
/// Pure leaf synchronization (`OnceLock` + `AtomicBool`s): never acquires
/// `BUILDING`, `WRAPS`, `SPANS`, or `pages::OWNERS`.
#[derive(Debug)]
pub(crate) struct LazyBacking {
    kind: LazyKind,
    len: usize,
    whole: OnceLock<Option<super::Wrapped>>,
    whole_resident: AtomicBool,
    pair_published: AtomicBool,
}

impl LazyBacking {
    pub(crate) fn new(va: usize, len: usize) -> Self {
        Self {
            kind: LazyKind::Step { va, from_cold_reap: false },
            len,
            whole: OnceLock::new(),
            whole_resident: AtomicBool::new(false),
            pair_published: AtomicBool::new(false),
        }
    }

    pub(crate) fn new_cold_reaped(va: usize, len: usize) -> Self {
        Self {
            kind: LazyKind::Step { va, from_cold_reap: true },
            len,
            whole: OnceLock::new(),
            whole_resident: AtomicBool::new(false),
            pair_published: AtomicBool::new(false),
        }
    }

    pub(crate) fn new_mach_vm_single_slice(
        section: Arc<MachVmSection>,
        slice_idx: usize,
        slice_off: usize,
        len: usize,
    ) -> Self {
        Self {
            kind: LazyKind::MachVmSingleSlice { section, slice_idx, slice_off },
            len,
            whole: OnceLock::new(),
            whole_resident: AtomicBool::new(false),
            pair_published: AtomicBool::new(false),
        }
    }

    pub(crate) fn new_mach_vm_cross_slice(
        section: Arc<MachVmSection>,
        base_offset: usize,
        len: usize,
    ) -> Self {
        Self {
            kind: LazyKind::MachVmCrossSlice { section, base_offset },
            len,
            whole: OnceLock::new(),
            whole_resident: AtomicBool::new(false),
            pair_published: AtomicBool::new(false),
        }
    }

    #[inline]
    pub(crate) fn is_lazy_step(&self) -> bool {
        matches!(self.kind, LazyKind::Step { .. })
    }

    #[cfg(test)]
    #[inline]
    fn is_from_cold_reap(&self) -> bool {
        matches!(self.kind, LazyKind::Step { from_cold_reap: true, .. })
    }

    /// Returns `(section, slice_idx, slice_off, is_single_slice)` for Mach-VM
    /// backings without triggering materialization.
    #[inline]
    fn mach_vm_info(&self) -> Option<(&Arc<MachVmSection>, usize, usize, bool)> {
        match &self.kind {
            LazyKind::MachVmSingleSlice { section, slice_idx, slice_off } => {
                Some((section, *slice_idx, *slice_off, true))
            }
            LazyKind::MachVmCrossSlice { section, base_offset } => {
                let sb = section.slice_bytes();
                Some((section, *base_offset / sb, *base_offset % sb, false))
            }
            LazyKind::Step { .. } => None,
        }
    }

    #[inline]
    fn mach_vm_offset(&self) -> Option<(&Arc<MachVmSection>, usize)> {
        match &self.kind {
            LazyKind::MachVmSingleSlice { section, slice_idx, slice_off } => {
                Some((section, *slice_idx * section.slice_bytes() + *slice_off))
            }
            LazyKind::MachVmCrossSlice { section, base_offset } => Some((section, *base_offset)),
            LazyKind::Step { .. } => None,
        }
    }

    #[inline]
    pub(crate) fn peek(&self) -> Option<super::Wrapped> {
        self.whole.get().copied().flatten()
    }

    #[inline]
    pub(crate) fn is_resident(&self) -> bool {
        self.whole_resident.load(Ordering::Acquire)
    }

    #[inline]
    pub(crate) fn mark_pair_published(&self) -> bool {
        !self.pair_published.swap(true, Ordering::AcqRel)
    }

    fn ensure_whole_resident(&self, handle: Handle) {
        if self.whole_resident.load(Ordering::Acquire) {
            return;
        }
        // Resident first, then flip `whole_resident`: any racing thread that
        // observes `whole_resident == false` also calls `make_resident` and
        // returns only once the buffer is in the residency set.
        if let Some(m) = super::metal() {
            m.make_resident(handle);
        }
        if !self.whole_resident.swap(true, Ordering::AcqRel) {
            LAZY[1].fetch_add(1, Ordering::Relaxed);
            LAZY[2].fetch_add(self.len as u64, Ordering::Relaxed);
        }
    }

    /// Pre-materializes the 32 MiB step as an unresident `MTLBuffer`
    /// (`wrap_deferred`, `ok == 2`) right before `alias::alias_region` calls
    /// `mach_vm_remap` over sub-pages inside `[va, va + len)`.
    fn materialize_deferred_pre_remap(&self) -> Option<super::Wrapped> {
        let LazyKind::Step { va, from_cold_reap } = self.kind else {
            return None;
        };
        *self.whole.get_or_init(|| {
            let m = super::metal()?;
            let made = wrap_writable(m, va, self.len, true)?;
            if from_cold_reap {
                COLD_REAP_STATS[3].fetch_add(1, Ordering::Relaxed);
            }
            Some(made)
        })
    }

    /// Materializes the backing via `wrap_writable` and ensures it is resident
    /// in the Metal residency set.
    pub(crate) fn materialize_whole_resident(&self) -> Option<super::Wrapped> {
        match &self.kind {
            LazyKind::Step { va, from_cold_reap } => {
                let va = *va;
                let from_cold_reap = *from_cold_reap;
                let wrapped = *self.whole.get_or_init(|| {
                    let m = super::metal()?;
                    let made = wrap_writable(m, va, self.len, false)?;
                    m.make_resident(made.handle);
                    if !self.whole_resident.swap(true, Ordering::AcqRel) {
                        LAZY[1].fetch_add(1, Ordering::Relaxed);
                        LAZY[2].fetch_add(self.len as u64, Ordering::Relaxed);
                    }
                    if from_cold_reap {
                        let rewrapped = COLD_REAP_STATS[3].fetch_add(1, Ordering::Relaxed) + 1;
                        if rewrapped == 1 || rewrapped % 16 == 0 {
                            tracing::info!(
                                rewrapped,
                                va = format_args!("{va:#x}"),
                                len_mib = self.len >> 20,
                                "WINMAC_WRAP_COLD_REAP: re-wrapped previously reaped cold step on demand"
                            );
                        }
                    }
                    Some(made)
                });
                let w = wrapped?;
                self.ensure_whole_resident(w.handle);
                Some(w)
            }
            LazyKind::MachVmSingleSlice { section, slice_idx, slice_off } => {
                let wrapped = *self.whole.get_or_init(|| {
                    let slice_w = section.materialize_slice(*slice_idx)?;
                    let mv_off = *slice_idx * section.slice_bytes() + *slice_off;
                    alias_pool_census_note_gpu_mach_vm(section.id(), mv_off, self.len);
                    Some(super::Wrapped {
                        handle: slice_w.handle,
                        gpu: slice_w.gpu + *slice_off as u64,
                    })
                });
                let w = wrapped?;
                self.whole_resident.store(true, Ordering::Release);
                Some(w)
            }
            LazyKind::MachVmCrossSlice { section, base_offset } => {
                let wrapped = *self.whole.get_or_init(|| {
                    let m = super::metal()?;
                    let made = wrap_writable(m, section.base() + *base_offset, self.len, false)?;
                    register_mach_vm_handles(made.handle, vec![section.clone()]);
                    alias_pool_census_note_slice_wrap(section.id());
                    alias_pool_census_note_gpu_mach_vm(section.id(), *base_offset, self.len);
                    Some(made)
                });
                let w = wrapped?;
                self.whole_resident.store(true, Ordering::Release);
                Some(w)
            }
        }
    }

    #[cfg(test)]
    fn new_synthetic_for_test(va: usize, len: usize, resolved: Option<super::Wrapped>, resident: bool) -> Self {
        let whole = OnceLock::new();
        if let Some(w) = resolved {
            let _ = whole.set(Some(w));
        }
        Self {
            kind: LazyKind::Step { va, from_cold_reap: false },
            len,
            whole,
            whole_resident: AtomicBool::new(resident),
            pair_published: AtomicBool::new(false),
        }
    }
}

/// `WINMAC_METAL_LAZY_MAT=1` (default OFF): defers `[device newBufferWithBytesNoCopy:]`
/// on 32 MiB `LAZY_STEP` commits until first GPU lookup or page-table exposure,
/// avoiding ~5.0 GiB of wired `IOGPU` `device.currentAllocatedSize` charge on
/// unused title/pager steps.
pub(crate) fn lazy_mat_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_LAZY_MAT");
        if on {
            tracing::info!(
                "WINMAC_METAL_LAZY_MAT=1: large title-commit LazySteps defer MTLBuffer creation until first GPU touch"
            );
        }
        on
    })
}

/// First presented frame at which `WINMAC_WRAP_COLD_REAP=1` may begin reaping untouched
/// post-boot cold 32 MiB `LAZY_STEP` buffers (strictly after boot/streaming `xmem` remaps).
const COLD_REAP_START_FRAME: u64 = 1500;
/// Hard upper frame bound for boot cold-step reaping (auto-stops earlier once
/// [`COLD_REAP_MAX_EMPTY_STREAK`] consecutive sweeps reap 0 steps, guaranteeing
/// `0` locks / `0.00 ms` overhead during driving while keeping 100% of the ~4.35 GiB VRAM win).
/// v5.0 (#78): widened `2400 -> 3600` so slow cold boots (late 3D entry) still reap the full window.
const COLD_REAP_END_FRAME: u64 = 3600;
const COLD_REAP_CADENCE_FRAMES: u64 = 30;
const COLD_REAP_BATCH_MAX: usize = 8;
/// v5.0 (#78): `2 -> 10` consecutive empty sweeps (300 frames) before the one-way auto-stop, so a
/// short streaming lull right after 3D entry can no longer latch `done` before the cold steps appear.
const COLD_REAP_MAX_EMPTY_STREAK: u64 = 10;

/// `WINMAC_WRAP_COLD_REAP=1` (default OFF): post-boot (`frame >= 1500`) cold-step `MTLBuffer`
/// reaping for untouched (`!touched`), non-resident (`lazy`), non-page-table-exposed,
/// non-`xmem`-aliased 32 MiB `LAZY_STEP` wraps verified as a single contiguous Mach VM object
/// (`Call::Wrap ok == 3`), transitioning each to `LazyBacking` for seamless on-demand re-wrap.
pub(crate) fn cold_reap_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_WRAP_COLD_REAP");
        if on {
            tracing::info!(
                start_frame = COLD_REAP_START_FRAME,
                end_frame = COLD_REAP_END_FRAME,
                cadence = COLD_REAP_CADENCE_FRAMES,
                batch_max = COLD_REAP_BATCH_MAX,
                max_empty_streak = COLD_REAP_MAX_EMPTY_STREAK,
                "WINMAC_WRAP_COLD_REAP=1: boot-bounded cold 32 MiB wrap-step reaping enabled (single-VM-object verified)"
            );
        }
        on
    })
}

/// Continue the existing lossless lazy-step transition during sustained pressure.
pub(super) fn idle_wraps_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_EVICT_IDLE_WRAPS"))
}

/// `[reaped_steps, reaped_bytes, probe_rejected, rewrapped_on_demand]` telemetry.
static COLD_REAP_STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// One-way auto-stop latch once boot reaping has drained all cold steps (or reached [`COLD_REAP_END_FRAME`]).
static COLD_REAP_DONE: AtomicBool = AtomicBool::new(false);
/// Consecutive sweeps in `[COLD_REAP_START_FRAME, COLD_REAP_END_FRAME)` that reaped 0 steps.
static COLD_REAP_EMPTY_STREAK: AtomicU64 = AtomicU64::new(0);

/// Whether the sweep is over at this frame, or never runs: it counts in frames, so the frame clock
/// keeps the title's rate until then (`crate::frame::pace`).
pub(crate) fn swept_after_start(frame: u64) -> bool {
    !cold_reap_on() || COLD_REAP_DONE.load(Ordering::Acquire) || frame >= COLD_REAP_END_FRAME
}

#[inline]
fn should_run_cold_reap(frame: u64, done: bool) -> bool {
    !done
        && frame >= COLD_REAP_START_FRAME
        && frame < COLD_REAP_END_FRAME
        && frame.is_multiple_of(COLD_REAP_CADENCE_FRAMES)
}

fn finish_cold_reap_sweep(batch_steps: usize, frame: u64, empty_streak: &AtomicU64, done: &AtomicBool) -> bool {
    let at_end = frame.saturating_add(COLD_REAP_CADENCE_FRAMES) >= COLD_REAP_END_FRAME;
    if batch_steps > 0 {
        empty_streak.store(0, Ordering::Relaxed);
        if at_end {
            done.store(true, Ordering::Release);
            return true;
        }
        return false;
    }
    let streak = empty_streak.fetch_add(1, Ordering::Relaxed) + 1;
    if streak >= COLD_REAP_MAX_EMPTY_STREAK || at_end {
        done.store(true, Ordering::Release);
        return true;
    }
    false
}

/// Owned lazy wrap handles made resident via [`resident_now`] (e.g. exposed in `pages::Table`
/// without going through `Wrap::used()`), never eligible for cold-step reaping.
static RESIDENT_BY_PAGES: Mutex<Option<std::collections::HashSet<Handle>>> = Mutex::new(None);

/// `wrap_id`s rejected by `wrap_probe_single_vm` (e.g. `xmem`-aliased / multi-VM-object steps)
/// so subsequent reap sweeps skip them in O(1) without re-probing.
static COLD_REAP_SKIPPED: Mutex<Option<std::collections::HashSet<u64>>> = Mutex::new(None);

impl Wrap {
    /// Returns the currently materialized `MTLBuffer` handle (if any) without
    /// triggering on-demand materialization.
    #[inline]
    fn current_handle(&self) -> Option<Handle> {
        if let Some(b) = &self.backing {
            b.peek().map(|w| w.handle).filter(|&h| h != 0)
        } else {
            (self.handle != 0).then_some(self.handle)
        }
    }

    #[inline]
    fn is_lazy_unresident(&self) -> bool {
        if let Some(b) = &self.backing {
            !b.is_resident()
        } else {
            self.lazy.load(Ordering::Acquire)
        }
    }

    #[inline]
    fn is_gpu_touched(&self) -> bool {
        self.touched.load(Ordering::Acquire) || self.backing.as_ref().is_some_and(|b| b.is_resident())
    }

    /// Marks this wrap touched by GPU work, materializes/makes-resident any
    /// deferred `LazyBacking`, and returns `(handle, gpu)`.
    fn used_resolved(&self) -> Option<(Handle, u64)> {
        if !self.touched.load(Ordering::Relaxed) {
            self.touched.store(true, Ordering::Release);
        }
        if let Some(b) = &self.backing {
            let w = b.materialize_whole_resident()?;
            if self.lazy.load(Ordering::Relaxed) {
                self.lazy.store(false, Ordering::Release);
            }
            if b.mark_pair_published()
                && let Some(id) = self.id
            {
                super::pages::publish_lazy_pair(id, w.gpu, self.len as u64);
            }
            return Some((w.handle, w.gpu));
        }
        self.used();
        Some((self.handle, self.gpu))
    }

    /// This wrap is handed to GPU work: it counts as touched, and a buffer
    /// that was left out of the residency set is resident when this
    /// returns.
    fn used(&self) {
        if !self.touched.load(Ordering::Relaxed) {
            self.touched.store(true, Ordering::Release);
        }
        if self.lazy.load(Ordering::Acquire) && !self.owned {
            // A view of a physical section made without residency
            // (`WINMAC_METAL_ALIAS_LAZY`): the section's buffer is
            // resident when this returns, whichever of its views came
            // first.
            section_pages_used(self.handle, self.gpu, self.len);
            resident_now(self.handle, 0);
            self.lazy.store(false, Ordering::Release);
        } else if self.lazy.load(Ordering::Acquire) {
            // Resident first, then no longer lazy: a second thread that
            // finds the flag still set makes the same call and is back
            // only when the buffer is resident too.
            if let Some(m) = super::metal() {
                m.make_resident(self.handle);
            }
            if self.lazy.swap(false, Ordering::AcqRel) {
                LAZY[1].fetch_add(1, Ordering::Relaxed);
                LAZY[2].fetch_add(self.len as u64, Ordering::Relaxed);
            }
        }
    }
}

/// mac: `WINMAC_METAL_LAZY_RESIDENCY=1` (off unless set): a commit of the
/// title's of [`LAZY_MIN`] bytes or more is wrapped as steps of [`LAZY_STEP`]
/// bytes, each a buffer of its own that is not resident until something
/// hands it to GPU work: a lookup here ([`Wrap::used`]) or a page of it
/// named in the page tables (`super::pages`), the only ways a shader
/// reaches title memory. A page the title committed and never wrote is not
/// wired then, so it does not exist. Late in the scripted scene 1.65 of the
/// 2.97 GiB of such commits had never been written
/// (`WINMAC_METAL_ZERO_SCAN`).
pub(crate) fn lazy_residency() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("WINMAC_METAL_LAZY_RESIDENCY").is_ok_and(|v| v != "0"))
}

/// mac (`WINMAC_METAL_ALIAS_LAZY`): the buffers of physical sections made
/// without residency (`crate::alias::MetalPhysicalHeap::new_lazy`), each
/// with `(bytes, resident, section_ordinal)`.
static LAZY_SECTIONS: RwLock<BTreeMap<Handle, (usize, bool, u64)>> = RwLock::new(BTreeMap::new());
static LAZY_SECTION_SEQ: AtomicU64 = AtomicU64::new(0);
static LAZY_SECTION_WARNED: AtomicBool = AtomicBool::new(false);

/// `handle` is the buffer of a physical section of `len` bytes made without
/// residency: a view of it is wrapped as not resident ([`wrap_slice`]).
pub(crate) fn section_lazy(handle: Handle, len: usize) {
    let ord = LAZY_SECTION_SEQ.fetch_add(1, Ordering::Relaxed);
    LAZY_SECTIONS.write().unwrap_or_else(|e| e.into_inner()).insert(handle, (len, false, ord));
}

/// The section whose buffer is `handle` is gone.
pub(crate) fn section_gone(handle: Handle) {
    if !LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner()).is_empty() {
        LAZY_SECTIONS.write().unwrap_or_else(|e| e.into_inner()).remove(&handle);
    }
}

/// Whether `handle` is a section's buffer that is not resident yet.
fn section_waits(handle: Handle) -> bool {
    LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner()).get(&handle).is_some_and(|s| !s.1)
}

/// A buffer left out of the residency set is handed to GPU work, or a page
/// of it is named in the page tables: resident when this returns. For a
/// section's buffer the bridge is asked once, not once for each of its
/// views; a second thread that finds it still waiting makes the same call
/// and is back only when the buffer is resident too.
///
/// `why`, counted for a section: 0 a lookup handed a view of it to GPU work,
/// 1 a page of it was named in the page tables.
fn alias_pool_census_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_ALIAS_POOL_CENSUS"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CensusKey {
    Buffer(Handle),
    MachVm(u64),
}

#[derive(Clone, Default)]
struct CensusEntry {
    alloc_bytes: u64,
    mapped_max_end: u64,
    mapped_16m_bits: u64,
    mapped_1m_bits: [u64; 16],
    gpu_16m_bits: u64,
    gpu_1m_bits: [u64; 16],
    gpu_slice_wraps: u64,
    cpu_res_bytes_max: u64,
    cpu_16m_bits_max: u64,
    mach_vm: Option<Weak<MachVmSection>>,
}

impl CensusEntry {
    fn mark_1m(bits: &mut [u64; 16], start: u64, end: u64) {
        if end <= start {
            return;
        }
        let first = (start >> 20).min(1023) as usize;
        let last = (end.saturating_sub(1) >> 20).min(1023) as usize;
        for mb in first..=last {
            bits[mb >> 6] |= 1u64 << (mb & 63);
        }
    }

    fn mark_16m(bits: &mut u64, start: u64, end: u64) {
        if end <= start {
            return;
        }
        let first = (start >> 24).min(63) as u32;
        let last = (end.saturating_sub(1) >> 24).min(63) as u32;
        for s in first..=last {
            *bits |= 1u64 << s;
        }
    }

    fn count_1m(bits: &[u64; 16]) -> u32 {
        bits.iter().map(|w| w.count_ones()).sum()
    }
}

struct AliasPoolCensus {
    by_key: std::collections::HashMap<CensusKey, CensusEntry>,
    last_log: Option<std::time::Instant>,
}

static ALIAS_POOL_CENSUS: Mutex<Option<AliasPoolCensus>> = Mutex::new(None);

pub(crate) fn alias_pool_census_register_buffer(handle: Handle, alloc_bytes: usize) {
    if !alias_pool_census_on() || handle == 0 {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(|| AliasPoolCensus {
        by_key: std::collections::HashMap::new(),
        last_log: None,
    });
    let entry = st.by_key.entry(CensusKey::Buffer(handle)).or_default();
    entry.alloc_bytes = entry.alloc_bytes.max(alloc_bytes as u64);
}

pub(crate) fn alias_pool_census_register_mach_vm(section: &Arc<MachVmSection>) {
    if !alias_pool_census_on() {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(|| AliasPoolCensus {
        by_key: std::collections::HashMap::new(),
        last_log: None,
    });
    let entry = st.by_key.entry(CensusKey::MachVm(section.id())).or_default();
    entry.alloc_bytes = entry.alloc_bytes.max(section.len() as u64);
    entry.mach_vm = Some(Arc::downgrade(section));
}

fn alias_pool_census_note_mapped(key: CensusKey, base_offset: usize, len: usize) {
    if !alias_pool_census_on() || len == 0 {
        return;
    }
    let probe_list: Option<Vec<(CensusKey, CensusEntry)>> = {
        let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
        let st = guard.get_or_insert_with(|| AliasPoolCensus {
            by_key: std::collections::HashMap::new(),
            last_log: None,
        });
        let start = base_offset as u64;
        let end = start.saturating_add(len as u64);
        let entry = st.by_key.entry(key).or_default();
        entry.mapped_max_end = entry.mapped_max_end.max(end);
        CensusEntry::mark_16m(&mut entry.mapped_16m_bits, start, end);
        CensusEntry::mark_1m(&mut entry.mapped_1m_bits, start, end);
        let due = st.last_log.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(5));
        if due {
            st.last_log = Some(std::time::Instant::now());
            let mut top: Vec<(CensusKey, CensusEntry)> =
                st.by_key.iter().map(|(&k, e)| (k, e.clone())).collect();
            top.sort_unstable_by(|a, b| {
                (b.1.alloc_bytes, b.1.mapped_max_end, b.1.mapped_16m_bits.count_ones()).cmp(&(
                    a.1.alloc_bytes,
                    a.1.mapped_max_end,
                    a.1.mapped_16m_bits.count_ones(),
                ))
            });
            top.truncate(5);
            Some(top)
        } else {
            None
        }
    };
    if let Some(top) = probe_list {
        alias_pool_census_log_top(top);
    }
}

fn alias_pool_census_note_gpu_buffer(handle: Handle, base_offset: usize, len: usize) {
    if !alias_pool_census_on() || handle == 0 || len == 0 {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_mut() else { return };
    let entry = st.by_key.entry(CensusKey::Buffer(handle)).or_default();
    let start = base_offset as u64;
    let end = start.saturating_add(len as u64);
    CensusEntry::mark_16m(&mut entry.gpu_16m_bits, start, end);
    CensusEntry::mark_1m(&mut entry.gpu_1m_bits, start, end);
}

fn alias_pool_census_note_gpu_mach_vm(section_id: u64, base_offset: usize, len: usize) {
    if !alias_pool_census_on() || len == 0 {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_mut() else { return };
    let entry = st.by_key.entry(CensusKey::MachVm(section_id)).or_default();
    let start = base_offset as u64;
    let end = start.saturating_add(len as u64);
    CensusEntry::mark_16m(&mut entry.gpu_16m_bits, start, end);
    CensusEntry::mark_1m(&mut entry.gpu_1m_bits, start, end);
}

fn alias_pool_census_note_slice_wrap(section_id: u64) {
    if !alias_pool_census_on() {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(|| AliasPoolCensus {
        by_key: std::collections::HashMap::new(),
        last_log: None,
    });
    st.by_key.entry(CensusKey::MachVm(section_id)).or_default().gpu_slice_wraps += 1;
}

/// Runs read-only `mincore()` probes OUTSIDE `ALIAS_POOL_CENSUS` and every hot
/// lock, updates high-water marks, and logs the top 5 sections.
fn alias_pool_census_log_top(mut top: Vec<(CensusKey, CensusEntry)>) {
    let m = super::metal();
    for (_, entry) in &mut top {
        if let (Some(metal), Some(weak)) = (m, entry.mach_vm.as_ref())
            && let Some(sec) = weak.upgrade()
            && let Some((res_bytes, cpu_bits)) = metal.probe_mincore(sec.base() as *const u8, sec.len())
        {
            entry.cpu_res_bytes_max = entry.cpu_res_bytes_max.max(res_bytes);
            entry.cpu_16m_bits_max |= cpu_bits;
        }
    }
    {
        let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.as_mut() {
            for (k, snap) in &top {
                if let Some(e) = st.by_key.get_mut(k) {
                    e.cpu_res_bytes_max = e.cpu_res_bytes_max.max(snap.cpu_res_bytes_max);
                    e.cpu_16m_bits_max |= snap.cpu_16m_bits_max;
                }
            }
        }
    }
    for (k, e) in top {
        let (kind, raw) = match k {
            CensusKey::Buffer(h) => ("buffer", h),
            CensusKey::MachVm(id) => ("mach_vm", id),
        };
        tracing::info!(
            kind,
            id = format_args!("{raw:#x}"),
            alloc_mib = e.alloc_bytes >> 20,
            mapped_mib = CensusEntry::count_1m(&e.mapped_1m_bits),
            mapped_hi_mib = e.mapped_max_end >> 20,
            mapped_16m = e.mapped_16m_bits.count_ones(),
            gpu_mib = CensusEntry::count_1m(&e.gpu_1m_bits),
            gpu_16m = e.gpu_16m_bits.count_ones(),
            gpu_slice_wraps = e.gpu_slice_wraps,
            cpu_res_mib = e.cpu_res_bytes_max >> 20,
            cpu_16m = e.cpu_16m_bits_max.count_ones(),
            slices_total = e.alloc_bytes.max(e.mapped_max_end).div_ceil(16 << 20),
            "alias pool census"
        );
    }
}

pub(crate) fn resident_now(handle: Handle, why: usize) {
    if handle != 0 {
        let mut seen = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner());
        seen.get_or_insert_with(std::collections::HashSet::new).insert(handle);
    }
    let known = LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner()).get(&handle).map(|s| s.1);
    if known == Some(true) {
        return;
    }
    if let Some(m) = super::metal() {
        m.make_resident(handle);
    }
    if known == Some(false)
        && let Some(s) = LAZY_SECTIONS.write().unwrap_or_else(|e| e.into_inner()).get_mut(&handle)
        && !s.1
    {
        s.1 = true;
        let (sec_len, sec_ord) = (s.0, s.2);
        SECTION_WHY[why.min(1)].fetch_add(1, Ordering::Relaxed);
        if sec_ord >= 1 && !LAZY_SECTION_WARNED.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                section = sec_ord + 1,
                handle = format_args!("{handle:#x}"),
                mib = sec_len >> 20,
                why,
                "WINMAC_METAL_ALIAS_LAZY: section #2/#3 became resident"
            );
        }
    }
}

/// The 64 KiB pages of sections made without residency that a view handed
/// to GPU work or named in the page tables has shown (by GPU address): what
/// sections of one page each would have had resident.
static SECTION_PAGES: Mutex<std::collections::BTreeSet<u64>> = Mutex::new(std::collections::BTreeSet::new());

/// A view of `len` bytes at GPU address `gpu` of the section whose buffer is
/// `handle` is used for the first time: its pages are counted.
pub(crate) fn section_pages_used(handle: Handle, gpu: u64, len: usize) {
    if !LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner()).contains_key(&handle) {
        return;
    }
    let mut pages = SECTION_PAGES.lock().unwrap_or_else(|e| e.into_inner());
    for page in (gpu >> 16)..(gpu + len as u64).div_ceil(1 << 16) {
        pages.insert(page);
    }
}

/// Sections made resident by a lookup and by a page named ([`resident_now`]).
static SECTION_WHY: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// For the alias pool's line: the sections made resident by a lookup and
/// by a page named in the page tables; then, of the views mapped now onto
/// sections made without residency, their bytes and the bytes of those a
/// lookup has handed to GPU work; then the bytes of the distinct pages used
/// ([`SECTION_PAGES`]).
pub(crate) fn lazy_section_use() -> [u64; 5] {
    let sections = LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner());
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let (mut mapped, mut touched) = (0u64, 0u64);
    for w in map.values().filter(|w| !w.owned && sections.contains_key(&w.handle)) {
        mapped += w.len as u64;
        if w.touched.load(Ordering::Relaxed) {
            touched += w.len as u64;
        }
    }
    let pages = SECTION_PAGES.lock().unwrap_or_else(|e| e.into_inner()).len() as u64;
    [SECTION_WHY[0].load(Ordering::Relaxed), SECTION_WHY[1].load(Ordering::Relaxed), mapped, touched, pages << 16]
}

/// (sections made without residency now, their bytes, those made resident
/// since, their bytes), for the alias pool's line (`super::poolheap`).
pub(crate) fn lazy_sections() -> [u64; 4] {
    let map = LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner());
    let mut n = [0u64; 4];
    for &(len, resident, _) in map.values() {
        n[0] += 1;
        n[1] += len as u64;
        if resident {
            n[2] += 1;
            n[3] += len as u64;
        }
    }
    n
}

const LAZY_STEP: usize = 32 << 20;
const LAZY_MIN: usize = 64 << 20;

/// mac: `WINMAC_METAL_LAZY_STEP_MB=<n>` (32 unless set; a power of two below it): the length of the steps a large commit is
/// wrapped as ([`lazy_residency`]). A step is wired whole once something uses a byte of it, and a range that runs over a
/// step's edge wires both, so shorter steps hold less memory. The bytes a shader finds are the same, only where a buffer
/// ends is another place.
fn lazy_step() -> usize {
    static BYTES: OnceLock<usize> = OnceLock::new();
    *BYTES.get_or_init(|| {
        let asked = std::env::var("WINMAC_METAL_LAZY_STEP_MB").ok();
        let bytes = lazy_step_of(asked.as_deref());
        if bytes != LAZY_STEP {
            tracing::info!(
                "WINMAC_METAL_LAZY_STEP_MB={}: the title's commits of {} MiB or more are wrapped in steps of {} MiB instead of {}",
                asked.unwrap_or_default(),
                LAZY_MIN >> 20,
                bytes >> 20,
                LAZY_STEP >> 20
            );
        }
        bytes
    })
}

fn lazy_step_of(asked: Option<&str>) -> usize {
    match asked.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(n) if n.is_power_of_two() && n <= LAZY_STEP >> 20 => n << 20,
        _ => LAZY_STEP,
    }
}

/// The pieces `(start, length)` a commit of `len` bytes at `at` is wrapped as, in steps of `step`.
fn steps_of_commit(at: usize, len: usize, step: usize) -> impl Iterator<Item = (usize, usize)> {
    (at..at + len).step_by(step).map(move |from| (from, (at + len - from).min(step)))
}
/// Steps wrapped without residency (count), those made resident since
/// (count, bytes), and the bytes of all steps.
static LAZY: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The commits wrapped as steps: their start and whole length, for the
/// release that names only the start.
static SPLIT: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// (steps wrapped without residency, steps made resident since, their
/// bytes, the bytes of all steps), for the frame summary's line.
pub(crate) fn lazy_counts() -> [u64; 4] {
    std::array::from_fn(|i| LAZY[i].load(Ordering::Relaxed))
}

/// Monotonic unique id for every wrap and span instance.
static NEXT_WRAP_ID: AtomicU64 = AtomicU64::new(1);

fn next_wrap_id() -> u64 {
    NEXT_WRAP_ID.fetch_add(1, Ordering::Relaxed)
}

/// Wraps by their start.
static WRAPS: RwLock<BTreeMap<usize, Wrap>> = RwLock::new(BTreeMap::new());
/// Ranges asked for that ran past their wrap, and lookups that found none.
static CROSSINGS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
/// Bytes wrapped now, wraps Metal refused, and wrap-addition epoch (for
/// descriptor heaps to retry forgotten slots only after new memory arrives).
static WRAPPED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static WRAP_EPOCH: AtomicU64 = AtomicU64::new(0);
/// Incremented whenever any touched wrap or span is removed/replaced, or a new
/// wrap lands immediately adjacent to a touched wrap (so an existing segment's
/// resolved addresses or root-view spans could change).
static MOVE_EPOCH: AtomicU64 = AtomicU64::new(1);

/// Dual-VA diagnostic switch (`WINMAC_DUAL_VA_DIAG=1`, default OFF).
pub(crate) fn dual_va_diag_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_DUAL_VA_DIAG");
        if on {
            tracing::info!(
                "WINMAC_DUAL_VA_DIAG=1: counting owned Metal spans over indirect count buffers and BLAS inputs"
            );
        }
        on
    })
}

/// Returns `true` if any span in `SPANS` with its own Metal buffer (`w.owned`)
/// overlaps `[va, va + len)`.
pub(crate) fn has_owned_span(va: u64, len: u64) -> bool {
    if va == 0 || len == 0 {
        return false;
    }
    let max_len = SPAN_MAX.load(Ordering::Relaxed) as usize;
    if max_len == 0 {
        return false;
    }
    let start = va as usize;
    let end = start.saturating_add(len as usize);
    let lowest = start.saturating_sub(max_len);
    let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
    spans
        .range((lowest, 0)..(end, 0))
        .any(|(&(s, l), w)| w.owned && s.saturating_add(l) > start)
}

/// mac (`WINMAC_M4_VIS_ALIAS=2`): what speaks against the GPU having one address for the title memory `[va, va + len)`, as
/// bits of [`super::one_address::why`]; 0 if nothing does. It has one if the wraps over it follow each other in one Metal
/// buffer, as a span over them that has no buffer of its own does, and if no span that has one shows any of its pages,
/// here or wherever else the title sees them.
pub(crate) fn second_address(va: u64, len: u64) -> u32 {
    use super::one_address::{is_shown_twice, why};
    /// More wraps than this are not followed.
    const MOST: usize = 1024;
    let start = va as usize;
    let Some(end) = start.checked_add(len as usize).filter(|_| va != 0 && len != 0) else { return why::UNKNOWN };
    if has_owned_span(va, len) {
        return why::TWICE;
    }
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let Some((&first, mut w)) = map.range(..=start).next_back().filter(|&(&at, w)| at + w.len > start) else {
        return why::UNKNOWN;
    };
    let (mut at, mut follows) = (first, None);
    for _ in 0..MOST {
        // One whose buffer is made late is known once it is; a late slice of a section never.
        let handle = match &w.backing {
            None => w.handle,
            Some(_) if w.owned => w.current_handle().unwrap_or(0),
            Some(_) => 0,
        };
        if handle == 0 || follows.is_some_and(|next| next != (handle, w.base_offset)) {
            return why::UNKNOWN;
        }
        if is_shown_twice(handle, w.base_offset + (start.max(at) - at), w.base_offset + (end.min(at + w.len) - at)) {
            return why::TWICE;
        }
        follows = Some((handle, w.base_offset + w.len));
        at += w.len;
        if at >= end {
            return 0;
        }
        match map.get(&at) {
            Some(next) => w = next,
            None => return why::UNKNOWN,
        }
    }
    why::UNKNOWN
}

/// What a span over the wraps in `[start, end)` shows: of each its buffer, its place there and its bytes.
fn pieces(map: &BTreeMap<usize, Wrap>, start: usize, end: usize) -> impl Iterator<Item = (Handle, usize, usize)> + '_ {
    map.range(start..end).map(|(_, w)| (w.current_handle().unwrap_or(0), w.base_offset, w.len))
}

/// `[indirect_count, blas_build_input, blas_refit_input, indirect_records]`
/// hit counters and first-32 log limiter for `WINMAC_DUAL_VA_DIAG=1`.
static DUAL_VA_DIAG_COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static DUAL_VA_DIAG_LOGS: AtomicU64 = AtomicU64::new(0);
static DUAL_VA_INDIRECT_BY_PROG: Mutex<Option<std::collections::HashMap<u64, u64>>> = Mutex::new(None);
static DUAL_VA_RECORDS_BY_PROG: Mutex<Option<std::collections::HashMap<u64, u64>>> = Mutex::new(None);

/// Records a dual-VA hit for an indirect command count buffer (`kind = 0`),
/// BLAS full-build vertex/index input (`kind = 1`), BLAS refit input (`kind = 2`),
/// or indirect command records buffer (`kind = 3`).
pub(crate) fn note_dual_va_hit(kind: u8, tag: u64, va: u64, len: u64) {
    let idx = (kind as usize).min(3);
    DUAL_VA_DIAG_COUNTS[idx].fetch_add(1, Ordering::Relaxed);
    if kind == 0 {
        let mut g = DUAL_VA_INDIRECT_BY_PROG.lock().unwrap_or_else(|e| e.into_inner());
        *g.get_or_insert_with(Default::default).entry(tag).or_insert(0) += 1;
    } else if kind == 3 {
        let mut g = DUAL_VA_RECORDS_BY_PROG.lock().unwrap_or_else(|e| e.into_inner());
        *g.get_or_insert_with(Default::default).entry(tag).or_insert(0) += 1;
    }
    let seq = DUAL_VA_DIAG_LOGS.fetch_add(1, Ordering::Relaxed);
    if seq < 32 {
        let label = match kind {
            0 => "indirect_count",
            1 => "blas_build",
            2 => "blas_refit",
            _ => "indirect_records",
        };
        tracing::warn!(
            hit = seq + 1,
            kind = label,
            tag = format_args!("{tag:#x}"),
            va = format_args!("{va:#x}"),
            len,
            "dual-va diag: range covered by owned Metal span"
        );
    }
}

/// Logs `WINMAC_DUAL_VA_DIAG=1` totals in the 5 s frame summary (no-op when OFF).
pub(crate) fn dual_va_diag_log() {
    if !dual_va_diag_on() {
        return;
    }
    let indirect = DUAL_VA_DIAG_COUNTS[0].load(Ordering::Relaxed);
    let blas_build = DUAL_VA_DIAG_COUNTS[1].load(Ordering::Relaxed);
    let blas_refit = DUAL_VA_DIAG_COUNTS[2].load(Ordering::Relaxed);
    let indirect_records = DUAL_VA_DIAG_COUNTS[3].load(Ordering::Relaxed);
    let top_fmt = |table: &Mutex<Option<std::collections::HashMap<u64, u64>>>| -> String {
        let mut top: Vec<(u64, u64)> = {
            let g = table.lock().unwrap_or_else(|e| e.into_inner());
            g.as_ref().map_or_else(Vec::new, |m| m.iter().map(|(&p, &c)| (p, c)).collect())
        };
        top.sort_unstable_by(|a, b| b.1.cmp(&a.1));
        top.truncate(8);
        top.into_iter().map(|(p, c)| format!("{p:#x}:{c}")).collect::<Vec<_>>().join(",")
    };
    tracing::info!(
        indirect,
        indirect_records,
        blas_build,
        blas_refit,
        indirect_progs = %top_fmt(&DUAL_VA_INDIRECT_BY_PROG),
        records_progs = %top_fmt(&DUAL_VA_RECORDS_BY_PROG),
        "dual-va diag summary"
    );
}

/// Incremented each time a new wrap is added.
pub(crate) fn wrap_epoch() -> u64 {
    WRAP_EPOCH.load(Ordering::Acquire)
}

/// mac: the spans made so far.
static SPAN_EPOCH: AtomicU64 = AtomicU64::new(0);

/// mac (`WINMAC_SLOT_LATE`): counts the wraps and spans added. While it and [`move_epoch`] stand, an address is found where
/// it was, or is not found again (`super::again`).
pub(crate) fn added_epoch() -> u64 {
    wrap_epoch().wrapping_add(SPAN_EPOCH.load(Ordering::Acquire))
}

/// Epoch bumped only when an active mapping/span could change out from under a
/// recorded segment (letting `queue::pump` skip `stream.resolved` otherwise).
pub(crate) fn move_epoch() -> u64 {
    MOVE_EPOCH.load(Ordering::Acquire)
}

/// Where `va` is: its wrap's handle, its offset in that buffer (`offset`), its
/// offset from the wrap's start (`wrap_offset`, matching `pages::Table` pairs),
/// its GPU address, and the bytes left in the wrap from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) handle: Handle,
    pub(crate) offset: u64,
    pub(crate) wrap_offset: u64,
    pub(crate) gpu: u64,
    pub(crate) left: usize,
    /// The wrap's page-table id (`super::pages`).
    pub(crate) id: Option<u32>,
    /// Unique instance id of the wrap or span that produced this place.
    pub(crate) wrap_id: u64,
}

/// `COLD_REAP` invariant: `w.used_resolved()` runs while holding `WRAPS.read()`,
/// materializing any `LazyBacking` and setting `touched = true` before returning `(handle, gpu)`.
/// Because `reap_cold_steps` transitions only under `BUILDING.write() -> WRAPS.write()` and re-checks
/// `is_cold_reap_candidate` (`!touched && lazy && backing.is_none()`), a step returned here can never
/// be cold-reaped out from under the caller.
fn find(map: &BTreeMap<usize, Wrap>, va: usize) -> Option<Place> {
    let (&start, w) = map.range(..=va).next_back()?;
    let offset = va - start;
    if offset >= w.len {
        return None;
    }
    let (handle, gpu) = w.used_resolved()?;
    if alias_pool_census_on()
        && !w.owned
        && w.backing.is_none()
        && handle != 0
        && !w.census_gpu_noted.load(Ordering::Relaxed)
        && !w.census_gpu_noted.swap(true, Ordering::Relaxed)
    {
        alias_pool_census_note_gpu_buffer(handle, w.base_offset, w.len);
    }
    Some(Place {
        handle,
        offset: (w.base_offset + offset) as u64,
        wrap_offset: offset as u64,
        gpu: gpu + offset as u64,
        left: w.len - offset,
        id: w.id,
        wrap_id: w.wrap_id,
    })
}

/// Where title address `va` (`len` bytes from it) is now, for a recorded
/// command submitted again (`stream::Stream::resolved`): its buffer, the
/// offset in it, the GPU address, and its page-table id; memory no wrap
/// holds, our scratch. Pins the wrap if called inside [`collecting`].
pub(crate) fn resolve(va: u64, len: u64) -> (super::Handle, u64, u64, u64, Option<u32>) {
    match translate(va, len) {
        Some(p) => (p.handle, p.offset, p.wrap_offset, p.gpu, p.id),
        None => super::pages::scratch().map_or((0, 0, 0, 0, None), |(handle, gpu)| (handle, 0, 0, gpu, None)),
    }
}

/// mac (`WINMAC_SLOT_LATE=check`): whether a wrap or span there is shows title address `va` as `is` asks, given where each
/// that holds it has it ([`resolve`]).
pub(crate) fn shown(va: u64, is: &dyn Fn(super::stream::Resolved) -> bool) -> bool {
    let va = va as usize;
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    if find(&map, va).is_some_and(|p| is((p.handle, p.offset, p.wrap_offset, p.gpu, p.id))) {
        return true;
    }
    let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
    let lowest = va.saturating_sub(SPAN_MAX.load(Ordering::Relaxed) as usize);
    spans.range((lowest, 0)..=(va, usize::MAX)).any(|(&(start, len), w)| {
        let at = va - start;
        at < len && is((w.handle, (w.base_offset + at) as u64, at as u64, w.gpu + at as u64, w.id))
    })
}

/// Resolves a root SRV/UAV read through a heap pair slot (`ROOT_SRV_VIEW` /
/// `ROOT_UAV_VIEW` / `ROOT_VIEW_OFFSET`), spanning contiguous mapped wraps so
/// shaders reading past a single 64 KiB physical-page view stay in bounds.
pub(crate) fn resolve_root_view(va: u64) -> (super::Handle, u64, u64, u64, Option<u32>) {
    match translate_root_view(va) {
        Some(p) => (p.handle, p.offset, p.wrap_offset, p.gpu, p.id),
        None => super::pages::scratch().map_or((0, 0, 0, 0, None), |(handle, gpu)| (handle, 0, 0, gpu, None)),
    }
}

/// Translates `va` for a root SRV/UAV bound through a descriptor-heap pair:
/// if adjacent mapped wraps continue past `va`'s wrap (e.g. 64 KiB XMem
/// physical-page views of a larger vertex/compute buffer), spans the
/// contiguous mapped run (up to the enclosing title buffer or a 16–32 MiB
/// aligned window, stopping at any unmapped gap) and ensures the span has a
/// heap pair slot (`Place::id`).
pub(crate) fn translate_root_view(va: u64) -> Option<Place> {
    const CHUNK: u64 = 16 << 20;
    const MAX_BUF: u64 = 32 << 20;
    let buf = crate::shadow::buffer_holding(va, 1);
    let (lo_limit, hi_limit) = match buf {
        Some((start, len)) if len <= MAX_BUF => (start as usize, start.saturating_add(len) as usize),
        Some((start, len)) => {
            let end = start.saturating_add(len);
            let lo = (va & !(CHUNK - 1)).max(start);
            let hi = lo.saturating_add(2 * CHUNK).min(end);
            (lo as usize, hi as usize)
        }
        None => {
            let lo = va & !(CHUNK - 1);
            (lo as usize, lo.saturating_add(2 * CHUNK) as usize)
        }
    };
    let va_u = va as usize;
    // mac (`WINMAC_PAGER_ARENA`): in the pager's arena the window ends with the step `va` lies in, where no
    // hand-out runs from one step into the next: each step is a buffer of its own, and a window over two is a
    // third buffer of 64 MiB over both.
    let (lo_limit, hi_limit) = crate::pager::within_step(va_u, lo_limit, hi_limit);
    // mac (`WINMAC_FIND_KEPT`): what an address of the same wrap, with the same window, was given; pinned, and only
    // then known to be there still.
    let keep = super::kept::on();
    let epoch = if keep { move_epoch() } else { 0 };
    let window = (lo_limit as u64, hi_limit as u64);
    if keep && let Some(hit) = super::kept::root(va, window, epoch) {
        collect(hit.handle);
        if move_epoch() == epoch {
            return Some(hit);
        }
    }
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let (&first, w) = match map.range(..=va_u).next_back() {
        Some((s, w)) if va_u - *s < w.len => (s, w),
        _ => {
            MISSES.fetch_add(1, Ordering::Relaxed);
            note_miss();
            return None;
        }
    };
    let first_end = first + w.len;
    // Fast path: this single wrap already reaches `hi_limit`, or no adjacent
    // wrap follows it. Use its existing wrap + page-table pair directly.
    let found = if first_end >= hi_limit || !map.contains_key(&first_end) {
        find(&map, va_u)
    } else {
        // Fast path for multi-wrap root views: if an existing span with a pair
        // id already covers `va` and reaches `hi_limit` (or ends at a gap),
        // use it directly without walking hundreds of 64 KiB wraps.
        let fast_span = {
            let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
            let max_len = SPAN_MAX.load(Ordering::Relaxed) as usize;
            let lowest = va_u.saturating_sub(max_len);
            spans
                .range((lowest, 0)..=(va_u, usize::MAX))
                .rev()
                .find(|&(&(s, l), w)| {
                    s + l > va_u && w.id.is_some() && (s + l >= hi_limit || !map.contains_key(&(s + l)))
                })
                .map(|(&(s, _), w)| {
                    let offset = va_u - s;
                    Place {
                        handle: w.handle,
                        offset: (w.base_offset + offset) as u64,
                        wrap_offset: offset as u64,
                        gpu: w.gpu + offset as u64,
                        left: w.len - offset,
                        id: w.id,
                        wrap_id: w.wrap_id,
                    }
                })
        };
        if let Some(p) = fast_span {
            Some(p)
        } else {
            // Walk forward over contiguous mapped wraps up to `hi_limit`, stopping
            // cleanly at the first unmapped gap rather than failing.
            let mut run_end = first_end;
            while run_end < hi_limit {
                let Some(next) = map.get(&run_end) else { break };
                run_end += next.len;
            }
            span_for_root_view(&map, va_u, first, run_end, lo_limit).or_else(|| find(&map, va_u))
        }
    };
    if let Some(p) = found {
        collect(p.handle);
        if keep {
            super::kept::keep_root(va, &p, (first as u64, first_end as u64), window, epoch);
        }
    }
    found
}

enum RunPlan {
    Legacy,
    MachVmSingleSlice {
        section: Arc<MachVmSection>,
        slice_idx: usize,
        first_slice_off: usize,
        notes: Vec<(u64, usize, usize)>,
        end: usize,
    },
    MachVmCrossSlice {
        sections: Vec<Arc<MachVmSection>>,
        notes: Vec<(u64, usize, usize)>,
        end: usize,
    },
}

/// Inspects wraps in `[run_start, run_end)` WITHOUT materializing any
/// `MachVmSection` slices so cross-slice / scattered spans never wire
/// unnecessary slice `MTLBuffer`s.
fn classify_run(map: &BTreeMap<usize, Wrap>, run_start: usize, run_end: usize) -> RunPlan {
    let mut cur = run_start;
    let mut any_mach_vm = false;
    let mut all_single_same = true;
    let mut first_mv: Option<(Arc<MachVmSection>, usize, usize)> = None;
    let mut expected_off = 0usize;
    let mut sections: Vec<Arc<MachVmSection>> = Vec::new();
    let mut notes: Vec<(u64, usize, usize)> = Vec::new();
    while cur < run_end {
        let Some(w) = map.get(&cur) else { break };
        if let Some(b) = w.backing.as_ref()
            && let Some((sec, slice_idx, slice_off, is_single)) = b.mach_vm_info()
        {
            any_mach_vm = true;
            let mv_off = slice_idx * sec.slice_bytes() + slice_off;
            notes.push((sec.id(), mv_off, w.len));
            if !sections.iter().any(|s| s.id() == sec.id()) {
                sections.push(sec.clone());
            }
            if !is_single {
                all_single_same = false;
            } else if let Some((ref fsec, fslice, _)) = first_mv {
                if sec.id() != fsec.id() || slice_idx != fslice || slice_off != expected_off {
                    all_single_same = false;
                }
                expected_off = slice_off + w.len;
            } else {
                first_mv = Some((sec.clone(), slice_idx, slice_off));
                expected_off = slice_off + w.len;
            }
        } else {
            all_single_same = false;
        }
        cur += w.len;
    }
    if !any_mach_vm {
        RunPlan::Legacy
    } else if all_single_same && let Some((section, slice_idx, first_slice_off)) = first_mv {
        RunPlan::MachVmSingleSlice {
            section,
            slice_idx,
            first_slice_off,
            notes,
            end: cur,
        }
    } else {
        RunPlan::MachVmCrossSlice { sections, notes, end: cur }
    }
}

/// Finds or builds a span covering `[va, run_end)` with an allocated heap pair
/// id, extending backward to contiguous wraps down to `lo_limit` so all root
/// views in the same chunk share one span. Under `WRAPS`' read lock (`map`).
fn span_for_root_view(map: &BTreeMap<usize, Wrap>, va: usize, first: usize, run_end: usize, lo_limit: usize) -> Option<Place> {
    let place_of = |start: usize, w: &Wrap| {
        let offset = va - start;
        Place {
            handle: w.handle,
            offset: (w.base_offset + offset) as u64,
            wrap_offset: offset as u64,
            gpu: w.gpu + offset as u64,
            left: w.len - offset,
            id: w.id,
            wrap_id: w.wrap_id,
        }
    };
    let find_key = |spans: &BTreeMap<(usize, usize), Wrap>, end: usize| -> Option<(usize, usize)> {
        let max_len = SPAN_MAX.load(Ordering::Relaxed) as usize;
        if end.saturating_sub(va) > max_len {
            return None;
        }
        let lowest = end.saturating_sub(max_len);
        spans.range((lowest, 0)..=(va, usize::MAX)).rev().find(|&(&(s, l), _)| s + l >= end).map(|(&k, _)| k)
    };
    // Read fast path: existing span already covers `[va, run_end)`.
    let need_pair_upgrade = {
        let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = find_key(&spans, run_end) {
            let w = &spans[&key];
            if w.id.is_some() {
                return Some(place_of(key.0, w));
            }
            true
        } else {
            false
        }
    };
    if need_pair_upgrade {
        let mut spans = SPANS.write().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = find_key(&spans, run_end) {
            let w = spans.get_mut(&key).unwrap();
            if w.id.is_none() {
                w.id = super::pages::add_pair(w.gpu, w.len as u64);
            }
            return Some(place_of(key.0, w));
        }
    }
    // Extend backward to contiguous wraps down to `lo_limit` so nearby meshes
    // share one span.
    let mut run_start = first;
    while run_start > lo_limit {
        let Some((&prev_start, prev)) = map.range(..run_start).next_back() else { break };
        if prev_start + prev.len != run_start || prev_start < lo_limit {
            break;
        }
        run_start = prev_start;
    }
    let (mut wrap, new_handle, cur) = match classify_run(map, run_start, run_end) {
        RunPlan::MachVmSingleSlice { section, slice_idx, first_slice_off, notes, end } => {
            if end <= va {
                return None;
            }
            let slice_w = section.materialize_slice(slice_idx)?;
            for (sid, off, len) in notes {
                alias_pool_census_note_gpu_mach_vm(sid, off, len);
            }
            (
                Wrap {
                    len: end - run_start,
                    handle: slice_w.handle,
                    base_offset: first_slice_off,
                    gpu: slice_w.gpu + first_slice_off as u64,
                    id: None,
                    wrap_id: next_wrap_id(),
                    owned: false,
                    touched: AtomicBool::new(true),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(true),
                },
                None,
                end,
            )
        }
        RunPlan::MachVmCrossSlice { sections, notes, end } => {
            if end <= va {
                return None;
            }
            let run_len = end - run_start;
            let m = super::metal()?;
            crate::pager::span_made(va, end - va, run_start, run_len);
            note_span_made(run_signature(map, run_start, end), run_len);
            let made = wrap_writable(m, run_start, run_len, false)?;
            for sec in &sections {
                alias_pool_census_note_slice_wrap(sec.id());
            }
            register_mach_vm_handles(made.handle, sections);
            for (sid, off, len) in notes {
                alias_pool_census_note_gpu_mach_vm(sid, off, len);
            }
            (
                Wrap {
                    len: run_len,
                    handle: made.handle,
                    base_offset: 0,
                    gpu: made.gpu,
                    id: None,
                    wrap_id: next_wrap_id(),
                    owned: true,
                    touched: AtomicBool::new(true),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(true),
                },
                Some((m, made.handle)),
                end,
            )
        }
        RunPlan::Legacy => {
            let first_wrap = map.get(&run_start)?;
            let (first_handle, first_gpu) = first_wrap.used_resolved()?;
            let first_base = first_wrap.base_offset;
            let mut same_section = !first_wrap.owned && first_handle != 0;
            let mut next_base = first_base + first_wrap.len;
            let mut cur = run_start + first_wrap.len;
            while cur < run_end {
                let Some(next) = map.get(&cur) else { break };
                let Some((next_handle, _)) = next.used_resolved() else { break };
                if next.owned || next_handle != first_handle || next.base_offset != next_base {
                    same_section = false;
                }
                next_base = next.base_offset + next.len;
                cur += next.len;
            }
            let run_len = cur - run_start;
            if cur <= va {
                return None;
            }
            if same_section {
                if alias_pool_census_on() {
                    alias_pool_census_note_gpu_buffer(first_handle, first_base, run_len);
                }
                (
                    Wrap {
                        len: run_len,
                        handle: first_handle,
                        base_offset: first_base,
                        gpu: first_gpu,
                        id: None,
                        wrap_id: next_wrap_id(),
                        owned: false,
                        touched: AtomicBool::new(true),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(true),
                    },
                    None,
                    cur,
                )
            } else {
                let m = super::metal()?;
                // mac (`WINMAC_PAGER_ARENA`): a span over steps, said (the first of them).
                crate::pager::span_made(va, cur - va, run_start, run_len);
                note_span_made(run_signature(map, run_start, cur), run_len);
                let made = wrap_writable(m, run_start, run_len, false)?;
                (
                    Wrap {
                        len: run_len,
                        handle: made.handle,
                        base_offset: 0,
                        gpu: made.gpu,
                        id: None,
                        wrap_id: next_wrap_id(),
                        owned: true,
                        touched: AtomicBool::new(true),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(true),
                    },
                    Some((m, made.handle)),
                    cur,
                )
            }
        }
    };
    let run_len = cur - run_start;
    let existing = {
        let mut spans = SPANS.write().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = find_key(&spans, cur) {
            let w = spans.get_mut(&key).unwrap();
            if w.id.is_none() {
                w.id = super::pages::add_pair(w.gpu, w.len as u64);
            }
            Some(place_of(key.0, w))
        } else if let Some(w) = spans.get_mut(&(run_start, run_len)) {
            if w.id.is_none() {
                w.id = super::pages::add_pair(w.gpu, w.len as u64);
            }
            Some(place_of(run_start, w))
        } else {
            wrap.id = super::pages::add_pair(wrap.gpu, run_len as u64);
            SPAN_MAX.fetch_max(run_len as u64, Ordering::Relaxed);
            let p = place_of(run_start, &wrap);
            if wrap.owned {
                super::one_address::shown_twice(wrap.wrap_id, pieces(map, run_start, run_start + run_len));
            }
            spans.insert((run_start, run_len), wrap);
            SPAN_EPOCH.fetch_add(1, Ordering::Release);
            return Some(p);
        }
    };
    if let Some((m, handle)) = new_handle {
        m.release(handle);
        release_mach_vm_handles(handle);
    }
    existing
}

/// mac, diagnostics (`WINMAC_METAL_HITCH_MS`): the physical pages a run of
/// wraps `[start, end)` shows, as a number: the sequence of each wrap's
/// buffer, offset in it and length. Two runs with the same number show the
/// same pages in the same order, wherever they are mapped.
fn run_signature(map: &BTreeMap<usize, Wrap>, start: usize, end: usize) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for (&at, w) in map.range(start..end) {
        let handle = w.current_handle().unwrap_or(at as u64);
        for word in [handle, w.base_offset as u64, w.len as u64] {
            h = (h ^ word).wrapping_mul(0x0000_0100_0000_01b3);
            h ^= h >> 29;
        }
    }
    h
}

/// mac, diagnostics: spans made as buffers of their own, by whether a span
/// over the same physical pages ([`run_signature`]) was made before in this
/// run: never; within 8 frames; within 120; longer ago. Calls and bytes,
/// since the last [`take_span_counts`]. Sizes how much a store of spans kept
/// by their pages would save: each one made is an allocation the residency
/// set takes in, and each one let go one it gives up.
static SPAN_SEEN: Mutex<Option<std::collections::HashMap<u64, u64>>> = Mutex::new(None);
static SPANS_MADE: [[AtomicU64; 2]; 4] = [const { [const { AtomicU64::new(0) }; 2] }; 4];

fn note_span_made(signature: u64, len: usize) {
    let frame = crate::frame::current();
    let mut seen = SPAN_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let before = seen.get_or_insert_with(Default::default).insert(signature, frame);
    let kind = match before.map(|at| frame.saturating_sub(at)) {
        None => 0,
        Some(0..=8) => 1,
        Some(9..=120) => 2,
        Some(_) => 3,
    };
    SPANS_MADE[kind][0].fetch_add(1, Ordering::Relaxed);
    SPANS_MADE[kind][1].fetch_add(len as u64, Ordering::Relaxed);
}

/// [`SPANS_MADE`], taken: `(calls, bytes)` for spans over pages never spanned
/// before, spanned within 8 frames, within 120, and longer ago.
pub(crate) fn take_span_counts() -> [(u64, u64); 4] {
    std::array::from_fn(|i| (SPANS_MADE[i][0].swap(0, Ordering::Relaxed), SPANS_MADE[i][1].swap(0, Ordering::Relaxed)))
}

/// Spans: one wrap over a run of adjacent wraps, made for ranges that cross
/// wraps (the title's GPU heaps are physical pages the runtime maps one
/// 64 KiB view at a time, each its own wrap, so a buffer there spans many;
/// Metal takes one wrap over adjacent mapped views). Keyed by `(start, len)`
/// so a longer span from the same start never orphans a shorter one;
/// released with the first of their wraps that goes. Changed under `WRAPS`'
/// lock.
static SPANS: RwLock<BTreeMap<(usize, usize), Wrap>> = RwLock::new(BTreeMap::new());
/// The longest span made: one starting further below an address cannot hold it.
static SPAN_MAX: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Default)]
struct CachedWrap {
    start: u64,
    end: u64,
    base_offset: u64,
    base_gpu: u64,
    handle: Handle,
    id: Option<u32>,
    wrap_id: u64,
}

fn persist_wrap_cache() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_PERSIST_WRAP_CACHE"))
}

struct WrapCache {
    active: u32,
    next: usize,
    epoch: u64,
    entries: [CachedWrap; 16],
}

impl WrapCache {
    const fn new() -> Self {
        Self {
            active: 0,
            next: 0,
            epoch: 0,
            entries: [CachedWrap {
                start: 0,
                end: 0,
                base_offset: 0,
                base_gpu: 0,
                handle: 0,
                id: None,
                wrap_id: 0,
            }; 16],
        }
    }
}

thread_local! {
    static WRAP_CACHE: std::cell::RefCell<WrapCache> = const { std::cell::RefCell::new(WrapCache::new()) };
}

/// `WINMAC_METAL_PUMP_WRAP_CACHE=1` (off unless
/// set). A pump looks every address of a batch's commands up in the wraps,
/// each lookup taking the wraps' lock; with the switch it keeps
/// the thread's cache of the last wraps found ([`WrapCacheGuard`]) for the
/// batch, as the heap slots' sync does, under the `BUILDING` it reads anyway.
pub(crate) fn pump_wrap_cache() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_PUMP_WRAP_CACHE");
        if on {
            tracing::info!("WINMAC_METAL_PUMP_WRAP_CACHE=1: a batch of submissions resolves its addresses with the thread's wrap cache");
        }
        on
    })
}

/// Scoped guard activating the thread-local 8-entry wrap translation cache.
/// Caller MUST hold `BUILDING.read()` for the entire lifetime of this guard
/// (drop this guard before dropping `BUILDING.read()`).
pub(crate) struct WrapCacheGuard;

impl WrapCacheGuard {
    pub(crate) fn enter() -> Self {
        let persist = persist_wrap_cache();
        WRAP_CACHE.with(|c| {
            let mut c = c.borrow_mut();
            if c.active == 0 {
                if persist {
                    let now = move_epoch();
                    if c.epoch != now {
                        c.epoch = now;
                        c.next = 0;
                        for e in &mut c.entries {
                            e.end = 0;
                        }
                    }
                } else {
                    c.next = 0;
                    for e in &mut c.entries {
                        e.end = 0;
                    }
                }
            }
            c.active += 1;
        });
        Self
    }
}

impl Drop for WrapCacheGuard {
    fn drop(&mut self) {
        let persist = persist_wrap_cache();
        WRAP_CACHE.with(|c| {
            let mut c = c.borrow_mut();
            c.active = c.active.saturating_sub(1);
            if !persist && c.active == 0 {
                for e in &mut c.entries {
                    e.end = 0;
                }
            }
        });
    }
}

/// The first address in `[va, va + len)` no wrap
/// holds, found by walking from the wrap holding `va` to the wrap that
/// starts where it ends, and so on; `None` where wraps hold all of it.
/// Where a view of the range is cut short, this is the page a wrap must
/// arrive on for the view to be made whole.
pub(crate) fn first_gap(va: u64, len: u64) -> Option<u64> {
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let end = va.saturating_add(len);
    let mut at = va;
    while at < end {
        match map.range(..=at as usize).next_back() {
            Some((&start, w)) if (at as usize) - start < w.len => at = (start + w.len) as u64,
            _ => return Some(at),
        }
    }
    None
}

/// The place of `va`, if it is in a wrap; `len` bytes from it lie in one
/// wrap, or in a span made over the run of adjacent wraps holding them
/// (else counted in [`crossings`], and the place in the first wrap given).
/// When called inside [`collecting`], pins the returned wrap while holding
/// `WRAPS`' read lock so a concurrent `unwrap` cannot bury it first.
pub(crate) fn translate(va: u64, len: u64) -> Option<Place> {
    translate_checked(va, len).map(|(p, _)| p)
}

/// Like [`translate`], also reporting whether the returned `Place` is a single
/// contiguous wrap (safe to range-cache for smaller sub-ranges while
/// `move_epoch` is unchanged) rather than a multi-wrap span.
pub(crate) fn translate_checked(va: u64, len: u64) -> Option<(Place, bool)> {
    translate_checked_source(va, len).map(|(p, is_single, _)| (p, is_single))
}

/// mac (`WINMAC_SLOT_DIRECT`): the place of `[va, va + len)` where one of the wraps this thread found last
/// ([`WrapCacheGuard`]) holds all of it, pinned as [`translate`] pins it; `None` for anything [`translate`] would have
/// to look up. An object that is `pinned` already is not pinned again.
#[inline]
pub(crate) fn translate_held(va: u64, len: u64, pinned: super::Handle) -> Option<Place> {
    let hit = WRAP_CACHE.with(|c| {
        let c = c.borrow();
        if c.active == 0 {
            return None;
        }
        // mac (`WINMAC_FIND_KEPT`): the thread's wraps by page. The slot builders' lock is held: the epoch stands.
        if super::kept::on() {
            return super::kept::wrap(va, len, move_epoch());
        }
        let end_need = va.checked_add(len.max(1))?;
        let limit = if persist_wrap_cache() { 16 } else { 8 };
        let e = c.entries[..limit].iter().find(|e| va >= e.start && end_need <= e.end)?;
        let d = va - e.start;
        Some(Place {
            handle: e.handle,
            offset: e.base_offset + d,
            wrap_offset: d,
            gpu: e.base_gpu + d,
            left: (e.end - va) as usize,
            id: e.id,
            wrap_id: e.wrap_id,
        })
    })?;
    if hit.wrap_id == 0 || hit.handle == 0 {
        return None;
    }
    if hit.handle != pinned {
        collect(hit.handle);
    }
    Some(hit)
}

/// mac (`WINMAC_SLOT_RUN`): counts `n` lookups of address 0 that [`translate`] was spared.
pub(crate) fn count_misses(n: u64) {
    MISSES.fetch_add(n, Ordering::Relaxed);
}

/// The wraps and spans that are `handle` now: start and length, and whether it is a span.
#[cfg(test)]
pub(crate) fn where_for_test(handle: super::Handle) -> Vec<(usize, usize, bool)> {
    let wraps = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
    wraps
        .iter()
        .filter(|(_, w)| w.handle == handle)
        .map(|(&at, w)| (at, w.len, false))
        .chain(spans.iter().filter(|(_, w)| w.handle == handle).map(|(&(at, _), w)| (at, w.len, true)))
        .collect()
}

/// Like [`translate_checked`], also returning `from_tls` as the 3rd tuple field:
/// `true` on a thread-local `WRAP_CACHE` hit, `false` on a `WRAPS.read()` tree lookup.
pub(crate) fn translate_checked_source(va: u64, len: u64) -> Option<(Place, bool, bool)> {
    if va == 0 {
        MISSES.fetch_add(1, Ordering::Relaxed);
        note_miss();
        return None;
    }
    let persist = persist_wrap_cache();
    let keep = super::kept::on();
    if !keep && let Some(hit) = WRAP_CACHE.with(|c| {
        let c = c.borrow();
        if c.active == 0 {
            return None;
        }
        let end_need = va.checked_add(len.max(1))?;
        let limit = if persist { 16 } else { 8 };
        for e in &c.entries[..limit] {
            if e.end != 0 && va >= e.start && end_need <= e.end {
                let d = va - e.start;
                return Some(Place {
                    handle: e.handle,
                    offset: e.base_offset + d,
                    wrap_offset: d,
                    gpu: e.base_gpu + d,
                    left: (e.end - va) as usize,
                    id: e.id,
                    wrap_id: e.wrap_id,
                });
            }
        }
        None
    }) {
        collect(hit.handle);
        return Some((hit, true, true));
    }
    // mac (`WINMAC_FIND_KEPT`): the thread's wraps by page instead; pinned, and only then known to be there still.
    let epoch = if keep { move_epoch() } else { 0 };
    if keep && let Some(hit) = super::kept::wrap(va, len, epoch) {
        collect(hit.handle);
        if move_epoch() == epoch {
            return Some((hit, true, true));
        }
    }
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let place = find(&map, va as usize);
    let mut is_single = true;
    let found = match place {
        Some(p) if (p.left as u64) < len => match span(&map, va as usize, len as usize) {
            Some(span) => {
                is_single = false;
                Some(span)
            }
            None => {
                CROSSINGS.fetch_add(1, Ordering::Relaxed);
                note_miss();
                place
            }
        },
        None => {
            MISSES.fetch_add(1, Ordering::Relaxed);
            note_miss();
            None
        }
        other => other,
    };
    if let Some(p) = found {
        collect(p.handle);
        if is_single && (p.left as u64) >= len && p.wrap_offset <= va && p.wrap_offset <= p.offset && p.wrap_offset <= p.gpu {
            if keep {
                super::kept::keep_wrap(va, &p, epoch);
                return Some((p, true, false));
            }
            WRAP_CACHE.with(|c| {
                let mut c = c.borrow_mut();
                if c.active > 0 {
                    let start = va - p.wrap_offset;
                    let end = va.saturating_add(p.left as u64);
                    let idx = c.next;
                    c.entries[idx] = CachedWrap {
                        start,
                        end,
                        base_offset: p.offset - p.wrap_offset,
                        base_gpu: p.gpu - p.wrap_offset,
                        handle: p.handle,
                        id: p.id,
                        wrap_id: p.wrap_id,
                    };
                    c.next = (idx + 1) & if persist { 15 } else { 7 };
                }
            });
        }
    }
    found.map(|p| (p, is_single, false))
}

/// A span holding `[va, va + len)`: one made already, else one made now
/// over the run of adjacent wraps from the one holding `va` (`None` where a
/// gap breaks the run, or Metal refuses it). Under `WRAPS`' lock (`map`).
fn span(map: &BTreeMap<usize, Wrap>, va: usize, len: usize) -> Option<Place> {
    let end = va.checked_add(len)?;
    let find_span = |spans: &BTreeMap<(usize, usize), Wrap>| -> Option<Place> {
        let max_len = SPAN_MAX.load(Ordering::Relaxed) as usize;
        if len > max_len {
            return None;
        }
        let lowest = end.saturating_sub(max_len);
        let (&(start, _), w) = spans.range((lowest, 0)..=(va, usize::MAX)).rev().find(|&(&(s, l), _)| s + l >= end)?;
        let offset = va - start;
        Some(Place {
            handle: w.handle,
            offset: (w.base_offset + offset) as u64,
            wrap_offset: offset as u64,
            gpu: w.gpu + offset as u64,
            left: w.len - offset,
            id: w.id,
            wrap_id: w.wrap_id,
        })
    };
    {
        let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = find_span(&spans) {
            return Some(p);
        }
    }
    // The run: wraps each starting where the last ended, up to `end`.
    let (&first, w) = map.range(..=va).next_back()?;
    let mut run_end = first + w.len;
    while run_end < end {
        match map.get(&run_end) {
            Some(next) => run_end += next.len,
            None => return None,
        }
    }
    let run_len = run_end - first;
    // Fast path: all views in the run are consecutive slices of the same
    // physical-section `MTLBuffer` (or same `MachVmSection` slice). Record a
    // virtual span (zero extra Metal wrap, zero residency churn) so unmapping
    // any constituent view still invalidates slots/typed views made from it.
    let (wrap, new_handle) = match classify_run(map, first, run_end) {
        RunPlan::MachVmSingleSlice { section, slice_idx, first_slice_off, notes, end: _ } => {
            let slice_w = section.materialize_slice(slice_idx)?;
            for (sid, off, l) in notes {
                alias_pool_census_note_gpu_mach_vm(sid, off, l);
            }
            (
                Wrap {
                    len: run_len,
                    handle: slice_w.handle,
                    base_offset: first_slice_off,
                    gpu: slice_w.gpu + first_slice_off as u64,
                    id: None,
                    wrap_id: next_wrap_id(),
                    owned: false,
                    touched: AtomicBool::new(true),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(true),
                },
                None,
            )
        }
        RunPlan::MachVmCrossSlice { sections, notes, end: _ } => {
            let m = super::metal()?;
            crate::pager::span_made(va, len, first, run_len);
            note_span_made(run_signature(map, first, run_end), run_len);
            let made = wrap_writable(m, first, run_len, false)?;
            for sec in &sections {
                alias_pool_census_note_slice_wrap(sec.id());
            }
            register_mach_vm_handles(made.handle, sections);
            for (sid, off, l) in notes {
                alias_pool_census_note_gpu_mach_vm(sid, off, l);
            }
            (
                Wrap {
                    len: run_len,
                    handle: made.handle,
                    base_offset: 0,
                    gpu: made.gpu,
                    id: None,
                    wrap_id: next_wrap_id(),
                    owned: true,
                    touched: AtomicBool::new(true),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(true),
                },
                Some((m, made.handle)),
            )
        }
        RunPlan::Legacy => {
            let (first_handle, first_gpu) = w.used_resolved()?;
            let first_base = w.base_offset;
            let mut same_section = !w.owned && first_handle != 0;
            let mut next_base = w.base_offset + w.len;
            let mut cur = first + w.len;
            while cur < end {
                let next = map.get(&cur)?;
                let (next_handle, _) = next.used_resolved()?;
                if next.owned || next_handle != first_handle || next.base_offset != next_base {
                    same_section = false;
                }
                next_base = next.base_offset + next.len;
                cur += next.len;
            }
            if same_section {
                if alias_pool_census_on() {
                    alias_pool_census_note_gpu_buffer(first_handle, first_base, run_len);
                }
                (
                    Wrap {
                        len: run_len,
                        handle: first_handle,
                        base_offset: first_base,
                        gpu: first_gpu,
                        id: None,
                        wrap_id: next_wrap_id(),
                        owned: false,
                        touched: AtomicBool::new(true),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(true),
                    },
                    None,
                )
            } else {
                let m = super::metal()?;
                // mac (`WINMAC_PAGER_ARENA`): a span over steps of the pager's arena, said (the first of them).
                crate::pager::span_made(va, len, first, run_len);
                note_span_made(run_signature(map, first, run_end), run_len);
                let made = wrap_writable(m, first, run_len, false)?;
                (
                    Wrap {
                        len: run_len,
                        handle: made.handle,
                        base_offset: 0,
                        gpu: made.gpu,
                        id: None,
                        wrap_id: next_wrap_id(),
                        owned: true,
                        touched: AtomicBool::new(true),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(true),
                    },
                    Some((m, made.handle)),
                )
            }
        }
    };
    let (w_handle, w_base, w_gpu, w_len, w_wrap_id) = (wrap.handle, wrap.base_offset, wrap.gpu, wrap.len, wrap.wrap_id);
    let existing = {
        let mut spans = SPANS.write().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = find_span(&spans) {
            Some(p)
        } else if let Some(w) = spans.get(&(first, run_len)) {
            let offset = va - first;
            Some(Place {
                handle: w.handle,
                offset: (w.base_offset + offset) as u64,
                wrap_offset: offset as u64,
                gpu: w.gpu + offset as u64,
                left: w.len - offset,
                id: None,
                wrap_id: w.wrap_id,
            })
        } else {
            SPAN_MAX.fetch_max(run_len as u64, Ordering::Relaxed);
            if wrap.owned {
                super::one_address::shown_twice(wrap.wrap_id, pieces(map, first, first + run_len));
            }
            spans.insert((first, run_len), wrap);
            SPAN_EPOCH.fetch_add(1, Ordering::Release);
            None
        }
    };
    if let Some(p) = existing {
        // Another thread raced and inserted a covering span first; nobody
        // has seen `made.handle` yet, so release it immediately.
        if let Some((m, handle)) = new_handle {
            m.release(handle);
            release_mach_vm_handles(handle);
        }
        return Some(p);
    }
    let offset = va - first;
    Some(Place {
        handle: w_handle,
        offset: (w_base + offset) as u64,
        wrap_offset: offset as u64,
        gpu: w_gpu + offset as u64,
        left: w_len - offset,
        id: None,
        wrap_id: w_wrap_id,
    })
}

/// `WINMAC_METAL_WRAP_FAST=1` (off unless set). A
/// wrap that overlaps none there is releases and changes no wrap, so it does
/// not need [`BUILDING`] for writing: it is added under the wraps' own lock.
/// Every wrap took `BUILDING` for writing, and every heap slot built on a
/// recording thread takes it for reading: while the world streams in (300
/// wraps a second) each recording thread stood 7 ms of a 49 ms frame waiting
/// to read it in `MetalHeap::sync_changed`, a third of the time it had work.
/// A slot that looked for the wrap just before it was added and missed is
/// made again by `wraps_arrived`, or by its own look at the wraps' epoch
/// after it noted the miss.
fn wrap_fast() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_WRAP_FAST");
        if on {
            tracing::info!("WINMAC_METAL_WRAP_FAST=1: a wrap that overlaps no other is added without the slot builders' lock");
        }
        on
    })
}

/// Whether a wrap of `map` holds a byte of `[at, at + len)`.
fn has_overlap(map: &BTreeMap<usize, Wrap>, at: usize, len: usize) -> bool {
    let end = at.saturating_add(len);
    map.range(at..end).next().is_some() || map.range(..at).next_back().is_some_and(|(&start, w)| start + w.len > at)
}

/// Registers a mapped physical-page view `[at, at + len)` backed by slice
/// `base_offset..base_offset + len` of an already-resident shared Metal buffer
/// `handle` (`gpu` is the slice's GPU address). No `newBufferWithBytesNoCopy`
/// call and no residency-set mutation occur.
pub(crate) fn wrap_slice(at: usize, len: usize, handle: Handle, base_offset: usize, gpu: u64) {
    if super::metal().is_none() || len == 0 || handle == 0 {
        return;
    }
    alias_pool_census_note_mapped(CensusKey::Buffer(handle), base_offset, len);
    let mut fast = wrap_fast();
    loop {
        // mac: without the slot builders' lock while the range overlaps no wrap ([`wrap_fast`]).
        let _building = (!fast).then(|| BUILDING.write().unwrap_or_else(|e| e.into_inner()));
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        if map
            .get(&at)
            .is_some_and(|w| w.len == len && w.handle == handle && w.base_offset == base_offset && w.gpu == gpu)
        {
            return;
        }
        if fast && has_overlap(&map, at, len) {
            // Wraps to release: with the lock, from the start.
            fast = false;
            continue;
        }
        let removed = if fast { Removed::default() } else { remove_in(&mut map, at, len) };
        if !removed.is_empty() {
            drop(map);
            drop(_building);
            finish_removed(removed);
            continue;
        }
        let adj_touched = map.range(..at).next_back().is_some_and(|(&s, w)| s + w.len == at && w.touched.load(Ordering::Acquire))
            || map.get(&at.saturating_add(len)).is_some_and(|w| w.touched.load(Ordering::Acquire));
        // mac (`WINMAC_METAL_ALIAS_LAZY`): a view of a section whose buffer is not resident yet.
        let lazy = section_waits(handle);
        let id = super::pages::added(at as u64, len as u64, gpu, lazy.then_some(handle));
        map.insert(
            at,
            Wrap {
                len,
                handle,
                base_offset,
                gpu,
                id,
                wrap_id: next_wrap_id(),
                owned: false,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(lazy),
                backing: None,
                census_gpu_noted: AtomicBool::new(false),
            },
        );
        WRAPPED.fetch_add(len as u64, Ordering::Relaxed);
        WRAP_EPOCH.fetch_add(1, Ordering::Release);
        if adj_touched {
            MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
        }
        WRAPS_MADE[4][0].fetch_add(1, Ordering::Relaxed);
        WRAPS_MADE[4][1].fetch_add(len as u64, Ordering::Relaxed);
        super::one_address::placed(handle, base_offset, len);
        drop(map);
        drop(_building);
        crate::descriptor::metal::wraps_arrived(at as u64, len as u64);
        return;
    }
}

/// Registers a mapped physical-page view `[at, at + len)` backed by a lazy
/// `MachVmSection` (`WINMAC_METAL_ALIAS_MACH_VM=1`) at byte offset
/// `base_offset..base_offset + len`. Zero `newBufferWithBytesNoCopy:` calls
/// occur until the first GPU lookup or page-table exposure.
pub(crate) fn wrap_mach_vm_slice(at: usize, len: usize, section: Arc<MachVmSection>, base_offset: usize) {
    if super::metal().is_none() || len == 0 {
        return;
    }
    let sid = section.id();
    alias_pool_census_note_mapped(CensusKey::MachVm(sid), base_offset, len);
    let sb = section.slice_bytes();
    let first_slice = base_offset / sb;
    let last_slice = (base_offset + len - 1) / sb;
    let single_slice = first_slice == last_slice;
    let slice_off = base_offset % sb;
    let mut fast = wrap_fast();
    loop {
        let _building = (!fast).then(|| BUILDING.write().unwrap_or_else(|e| e.into_inner()));
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        if map.get(&at).is_some_and(|w| {
            w.len == len
                && w.backing
                    .as_ref()
                    .and_then(|b| b.mach_vm_offset())
                    .is_some_and(|(s, off)| s.id() == sid && off == base_offset)
        }) {
            return;
        }
        if fast && has_overlap(&map, at, len) {
            fast = false;
            continue;
        }
        let removed = if fast { Removed::default() } else { remove_in(&mut map, at, len) };
        if !removed.is_empty() {
            drop(map);
            drop(_building);
            finish_removed(removed);
            continue;
        }
        let adj_touched = map
            .range(..at)
            .next_back()
            .is_some_and(|(&s, w)| s + w.len == at && w.is_gpu_touched())
            || map.get(&at.saturating_add(len)).is_some_and(Wrap::is_gpu_touched);
        let (backing, owned, wrap_base_off) = if single_slice {
            (
                Arc::new(LazyBacking::new_mach_vm_single_slice(
                    section.clone(),
                    first_slice,
                    slice_off,
                    len,
                )),
                false,
                slice_off,
            )
        } else {
            (
                Arc::new(LazyBacking::new_mach_vm_cross_slice(
                    section.clone(),
                    base_offset,
                    len,
                )),
                true,
                0,
            )
        };
        let id = super::pages::added_lazy(at as u64, len as u64, backing.clone());
        map.insert(
            at,
            Wrap {
                len,
                handle: 0,
                base_offset: wrap_base_off,
                gpu: 0,
                id,
                wrap_id: next_wrap_id(),
                owned,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(true),
                backing: Some(backing),
                census_gpu_noted: AtomicBool::new(true),
            },
        );
        WRAPPED.fetch_add(len as u64, Ordering::Relaxed);
        WRAP_EPOCH.fetch_add(1, Ordering::Release);
        if adj_touched {
            MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
        }
        WRAPS_MADE[4][0].fetch_add(1, Ordering::Relaxed);
        WRAPS_MADE[4][1].fetch_add(len as u64, Ordering::Relaxed);
        drop(map);
        drop(_building);
        crate::descriptor::metal::wraps_arrived(at as u64, len as u64);
        return;
    }
}

/// mac, diagnostics: wraps made that are buffers of their own (each one an
/// allocation added to the residency set), by who asked: the title's commits
/// (`crate::title_memory_committed`), mapped views of physical pages that
/// are not slices of a Metal-backed section (`crate::physical_runs::mapped`),
/// the lists' own memory, others; calls and bytes, since the last
/// [`take_wrap_counts`]. And the mapped views that are slices (no allocation).
static WRAPS_MADE: [[AtomicU64; 2]; 5] = [const { [const { AtomicU64::new(0) }; 2] }; 5];

/// [`WRAPS_MADE`], taken: `(calls, bytes)` for commits, mapped views, lists,
/// others and slices.
pub(crate) fn take_wrap_counts() -> [(u64, u64); 5] {
    std::array::from_fn(|i| (WRAPS_MADE[i][0].swap(0, Ordering::Relaxed), WRAPS_MADE[i][1].swap(0, Ordering::Relaxed)))
}

/// Wraps `len` bytes of committed memory at `at` (page-aligned), unless a
/// wrap already starts there with that length. Ranges overlapping older
/// wraps replace them (the memory was released and committed again).
#[track_caller]
pub(crate) fn wrap(at: usize, len: usize) {
    let Some(m) = super::metal() else { return };
    if len == 0 {
        return;
    }
    let asked = std::panic::Location::caller().file();
    let who = if asked.ends_with("lib.rs") {
        0
    } else if asked.ends_with("physical_runs.rs") {
        1
    } else if asked.contains("list") {
        2
    } else {
        3
    };
    // mac: a large commit of the title's as steps that are resident once
    // used (`lazy_residency`).
    if who == 0 && len >= LAZY_MIN && lazy_residency() {
        SPLIT.lock().unwrap_or_else(|e| e.into_inner()).insert(at, len);
        for (from, bytes) in steps_of_commit(at, len, lazy_step()) {
            wrap_range(m, from, bytes, who, true);
        }
        return;
    }
    wrap_range(m, at, len, who, false);
}

/// mac (`WINMAC_PAGER_ARENA`, `crate::pager`): a step of the pager's arena,
/// committed just now, wrapped; with `lazy` as a step of a large commit is:
/// not resident until used, where `WINMAC_METAL_LAZY_RESIDENCY` is on.
pub(crate) fn wrap_step(at: usize, len: usize, lazy: bool) {
    let Some(m) = super::metal() else { return };
    wrap_range(m, at, len, 0, lazy && lazy_residency());
}

/// mac (`crate::pager`): whether the wrap that starts at `at` is one, and
/// its buffer still not resident (nothing has handed it to GPU work).
pub(crate) fn step_waits(at: usize) -> bool {
    WRAPS.read().unwrap_or_else(|e| e.into_inner()).get(&at).is_some_and(Wrap::is_lazy_unresident)
}

/// [`wrap`]'s one range; `lazy`: its buffer is not resident until used.
fn wrap_range(m: &super::Metal, at: usize, len: usize, who: usize, lazy: bool) {
    let mut fast = wrap_fast();
    loop {
        // mac: without the slot builders' lock while the range overlaps no wrap ([`wrap_fast`]).
        let _building = (!fast).then(|| BUILDING.write().unwrap_or_else(|e| e.into_inner()));
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        if map.get(&at).is_some_and(|w| w.len == len) {
            return;
        }
        if fast && has_overlap(&map, at, len) {
            // Wraps to release: with the lock, from the start.
            fast = false;
            continue;
        }
        // Remove any overlapping wraps before waiting for the GPU so no new
        // submission or heap mirror can pick them up while we drain.
        let removed = if fast { Removed::default() } else { remove_in(&mut map, at, len) };
        if !removed.is_empty() {
            drop(map);
            drop(_building);
            finish_removed(removed);
            continue;
        }
        if lazy && lazy_mat_on() {
            let adj_touched = map
                .range(..at)
                .next_back()
                .is_some_and(|(&s, prev)| s + prev.len == at && prev.is_gpu_touched())
                || map.get(&at.saturating_add(len)).is_some_and(Wrap::is_gpu_touched);
            LAZY[0].fetch_add(1, Ordering::Relaxed);
            LAZY[3].fetch_add(len as u64, Ordering::Relaxed);
            let backing = Arc::new(LazyBacking::new(at, len));
            let id = super::pages::added_lazy(at as u64, len as u64, backing.clone());
            map.insert(
                at,
                Wrap {
                    len,
                    handle: 0,
                    base_offset: 0,
                    gpu: 0,
                    id,
                    wrap_id: next_wrap_id(),
                    owned: true,
                    touched: AtomicBool::new(false),
                    lazy: AtomicBool::new(true),
                    backing: Some(backing),
                    census_gpu_noted: AtomicBool::new(false),
                },
            );
            WRAPPED.fetch_add(len as u64, Ordering::Relaxed);
            WRAP_EPOCH.fetch_add(1, Ordering::Release);
            if adj_touched {
                MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
            }
            WRAPS_MADE[who][0].fetch_add(1, Ordering::Relaxed);
            WRAPS_MADE[who][1].fetch_add(len as u64, Ordering::Relaxed);
            drop(map);
            drop(_building);
            crate::descriptor::metal::wraps_arrived(at as u64, len as u64);
            return;
        }
        let wrapped = match wrap_writable(m, at, len, lazy) {
            Some(w) => {
                let adj_touched = map.range(..at).next_back().is_some_and(|(&s, prev)| s + prev.len == at && prev.touched.load(Ordering::Acquire))
                    || map.get(&at.saturating_add(len)).is_some_and(|next| next.touched.load(Ordering::Acquire));
                if lazy {
                    LAZY[0].fetch_add(1, Ordering::Relaxed);
                    LAZY[3].fetch_add(len as u64, Ordering::Relaxed);
                }
                let id = super::pages::added(at as u64, len as u64, w.gpu, lazy.then_some(w.handle));
                let wrap_id = next_wrap_id();
                if who == 1 {
                    // A view of pages the title may see elsewhere too, each view with a buffer of its own.
                    super::one_address::shown_twice(wrap_id, std::iter::once((w.handle, 0, len)));
                }
                map.insert(
                    at,
                    Wrap {
                        len,
                        handle: w.handle,
                        base_offset: 0,
                        gpu: w.gpu,
                        id,
                        wrap_id,
                        owned: true,
                        touched: AtomicBool::new(false),
                        lazy: AtomicBool::new(lazy),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(false),
                    },
                );
                WRAPPED.fetch_add(len as u64, Ordering::Relaxed);
                WRAP_EPOCH.fetch_add(1, Ordering::Release);
                if adj_touched {
                    MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
                }
                WRAPS_MADE[who][0].fetch_add(1, Ordering::Relaxed);
                WRAPS_MADE[who][1].fetch_add(len as u64, Ordering::Relaxed);
                true
            }
            None => {
                if REFUSED.fetch_add(1, Ordering::Relaxed) == 0 {
                    tracing::warn!(at = format_args!("{at:#x}"), len, "metal: title memory could not be wrapped");
                }
                false
            }
        };
        drop(map);
        drop(_building);
        if wrapped {
            crate::descriptor::metal::wraps_arrived(at as u64, len as u64);
        }
        return;
    }
}

/// Releases every wrap that overlaps `[at, at + len)` (`len` 0: the wrap
/// starting at `at`). Before the memory is released or unmapped.
///
/// The GPU runs behind the title: work submitted before the title unmaps
/// memory may not have run yet, and it reaches the memory's physical pages
/// through the wrap, which the title may map elsewhere next for its own
/// data. So everything submitted runs first. On the D3D12 path such writes
/// land in copies of title memory instead.
/// Materializes any unmaterialized `LazyBacking` steps overlapping `[at, at + len)`
/// as deferred (unresident) `MTLBuffer`s right before `mach_vm_remap` overwrites
/// sub-pages with `IOGPU` memory (`crate::alias`), so `newBufferWithBytesNoCopy:`
/// runs while `[step_va, step_va + step_len)` is still homogeneous anonymous VM
/// (100% identical to stock `wrap_deferred` timing, `0` refused wraps).
pub(crate) fn pre_remap_materialize(at: usize, len: usize) {
    if len == 0 || super::metal().is_none() {
        return;
    }
    let end = at.saturating_add(len);
    let backings: Vec<Arc<LazyBacking>> = {
        let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
        map.range(..end)
            .rev()
            .take_while(|&(&start, w)| start + w.len > at)
            .filter_map(|(_, w)| {
                let b = w.backing.as_ref()?;
                (b.is_lazy_step() && b.whole.get().is_none()).then(|| b.clone())
            })
            .collect()
    };
    for b in backings {
        let _ = b.materialize_deferred_pre_remap();
    }
}

/// Runs `body` over `[at, at + len)` with every committed page temporarily writable so Metal
/// maps the pages read-write in the GPU MMU even when the write watch currently guards them
/// read-only. When `guard_watch` is `true`, synchronizes with `watch::keep_writable_for_wrap`
/// first so `VirtualQuery` never captures watch's `PAGE_READONLY` and never slams
/// `PAGE_READONLY` back onto live concurrent `watch::writing` or fault-opened pages on restore.
pub(crate) fn with_writable_pages<T>(at: usize, len: usize, guard_watch: bool, body: impl FnOnce() -> T) -> T {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualProtect, VirtualQuery,
    };
    let _keep_rw = if guard_watch {
        Some(crate::watch::keep_writable_for_wrap(at, len))
    } else {
        None
    };
    let end = at.saturating_add(len);
    let mut changed = Vec::new();
    let mut here = at;
    while here < end {
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query of our own address space.
        if unsafe { VirtualQuery(here as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        let region_end = (info.BaseAddress as usize + info.RegionSize).min(end);
        if info.State == MEM_COMMIT && info.Protect != PAGE_READWRITE && info.Protect != PAGE_EXECUTE_READWRITE {
            let mut old = 0;
            // SAFETY: committed title memory, given its protection back below.
            if unsafe { VirtualProtect(here as *const _, region_end - here, PAGE_READWRITE, &mut old) } != 0 {
                changed.push((here, region_end - here, old));
            }
        }
        here = region_end.max(here + 1);
    }
    let out = body();
    // Every `watch`-guarded page was already opened to `PAGE_READWRITE` by `_keep_rw` before
    // `VirtualQuery` above (and held in `g.busy` so `watch::take` cannot re-protect it), so
    // `changed` is empty for watch-managed memory and this loop only restores non-watch protections.
    for (from, bytes, old) in changed {
        let mut was = 0;
        // SAFETY: as above.
        unsafe { VirtualProtect(from as *const _, bytes, old, &mut was) };
        // Any CPU write that landed while the page was temporarily read-write
        // did not fault into `watch`; mark trackers over the range dirty.
        crate::watch::notify_written(from, bytes);
    }
    out
}

/// Wraps `[at, at + len)` of title memory for the GPU with every page
/// temporarily writable so Metal maps the pages read-write in the GPU MMU
/// even when the write watch currently guards them read-only.
fn wrap_writable(m: &super::Metal, at: usize, len: usize, lazy: bool) -> Option<super::Wrapped> {
    with_writable_pages(at, len, true, || {
        if lazy { m.wrap_deferred(at as *const u8, len) } else { m.wrap(at as *const u8, len) }
    })
}

/// Taken shared while a heap slot is built from title memory (the wrap
/// found, its texture buffer made or reused, the slot noted as made from
/// it: `descriptor::metal`), and exclusively before wraps are released, so
/// that a release cannot fall between those steps. One did: it left a slot
/// with a texture buffer whose buffer had left the residency set, and the
/// GPU faulted on it (deterministic per run, never alone in a test).
pub(crate) static BUILDING: super::gate::Gate = super::gate::Gate::new();

/// Whether `[at, at + len)` is wholly covered by one or more contiguous live
/// wraps in `map`, without marking any wrap as GPU-touched (`Wrap::used`).
fn wraps_cover(map: &BTreeMap<usize, Wrap>, at: usize, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    let Some(end) = at.checked_add(len) else {
        return false;
    };
    let Some((&first, w)) = map.range(..=at).next_back() else {
        return false;
    };
    if at - first >= w.len {
        return false;
    }
    let Some(mut run_end) = first.checked_add(w.len) else {
        return false;
    };
    if run_end >= end {
        return true;
    }
    for (&next_start, next_w) in map.range(run_end..end) {
        if next_start != run_end {
            return false;
        }
        let Some(next_end) = next_start.checked_add(next_w.len) else {
            return false;
        };
        run_end = next_end;
        if run_end >= end {
            return true;
        }
    }
    false
}

/// Runs `f` with a raw pointer to `[at, at + len)` while holding [`BUILDING`]'s
/// read lock when `[at, at + len)` is wholly covered by one or more contiguous
/// live wraps in [`WRAPS`].
///
/// Every unmap/decommit/detach path (`unwrap`, `unwrap_deferred`,
/// `unwrap_deferred_batch`) takes `BUILDING.write()` and removes the wrap(s)
/// from `WRAPS` before detaching or freeing the virtual pages, so `[at, at + len)`
/// stays mapped and readable for the duration of `f` with zero kernel syscalls.
/// Callers must access the pointer via raw unaligned/copy reads rather than
/// creating `&[u8]` references, because title CPU threads may concurrently
/// mutate neighboring bytes in the same wrap.
pub(crate) fn with_wrapped_ptr<R>(at: usize, len: usize, f: impl FnOnce(*const u8, usize) -> R) -> Option<R> {
    if len == 0 {
        return Some(f(std::ptr::NonNull::<u8>::dangling().as_ptr(), 0));
    }
    at.checked_add(len)?;
    let _building = BUILDING.read().unwrap_or_else(|e| e.into_inner());
    {
        let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
        if !wraps_cover(&map, at, len) {
            return None;
        }
    }
    Some(f(at as *const u8, len))
}

/// Metal objects over title memory that went (wraps, spans, their texture
/// buffers), with the frame they went in: lists the title recorded before
/// and submits after may still name them (copies, root views, vertex and
/// index buffers, indirect arguments take their GPU addresses when
/// recorded), so they are released only a few frames on, once the GPU has
/// run everything submitted by then.
static GRAVE: Mutex<VecDeque<(u64, Gone)>> = Mutex::new(VecDeque::new());

/// What [`GRAVE`] keeps: a Metal object, or memory of ours to free.
enum Gone {
    Object(super::Handle),
    Memory(usize),
}

/// Frames a gone object waits before its release.
pub(super) const GRAVE_FRAMES: u64 = 4;

/// Releases `handle` once no list may still name it ([`GRAVE`]).
pub(crate) fn bury(handle: super::Handle) {
    if handle == 0 {
        return;
    }
    // Named by a recorded segment or in-flight submission: released once none does.
    {
        let mut state = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = state.get_or_insert_with(PinState::default);
        if state.counts.contains_key(&handle) {
            state.buried.insert(handle);
            return;
        }
    }
    GRAVE.lock().unwrap_or_else(|e| e.into_inner()).push_back((crate::frame::current(), Gone::Object(handle)));
}

/// Releases a texture buffer view over title memory once no list may still name it.
pub(crate) fn bury_view(handle: super::Handle) {
    bury(handle);
}

/// Releases a wrap or span once no list may still name it.
fn bury_wrap(w: &Wrap) {
    if let Some(h) = w.current_handle() {
        bury(h);
    }
}

/// Frees memory of ours at `at` (a `VirtualAlloc`) once no list may still
/// read it, as [`bury`] releases objects.
pub(crate) fn bury_memory(at: *mut u8) {
    GRAVE.lock().unwrap_or_else(|e| e.into_inner()).push_back((crate::frame::current(), Gone::Memory(at as usize)));
}

fn metal_fast_pins() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_FAST_PINS"))
}

#[derive(Default)]
struct PinHandleHasher(u64);

impl std::hash::Hasher for PinHandleHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.0 = (n ^ (n >> 29)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

type PinBuildHasher = std::hash::BuildHasherDefault<PinHandleHasher>;

enum PinCounts {
    Std(std::collections::HashMap<super::Handle, u32>),
    Fast(std::collections::HashMap<super::Handle, u32, PinBuildHasher>),
}

impl Default for PinCounts {
    fn default() -> Self {
        if metal_fast_pins() {
            Self::Fast(std::collections::HashMap::with_hasher(Default::default()))
        } else {
            Self::Std(std::collections::HashMap::new())
        }
    }
}

impl PinCounts {
    #[inline]
    fn contains_key(&self, h: &super::Handle) -> bool {
        match self {
            Self::Std(m) => m.contains_key(h),
            Self::Fast(m) => m.contains_key(h),
        }
    }

    #[inline]
    fn inc(&mut self, h: super::Handle) {
        match self {
            Self::Std(m) => *m.entry(h).or_default() += 1,
            Self::Fast(m) => *m.entry(h).or_default() += 1,
        }
    }

    #[inline]
    fn dec_removed(&mut self, h: &super::Handle) -> bool {
        match self {
            Self::Std(m) => {
                if let Some(n) = m.get_mut(h) {
                    *n -= 1;
                    if *n == 0 {
                        m.remove(h);
                        return true;
                    }
                }
                false
            }
            Self::Fast(m) => {
                if let Some(n) = m.get_mut(h) {
                    *n -= 1;
                    if *n == 0 {
                        m.remove(h);
                        return true;
                    }
                }
                false
            }
        }
    }

    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::Std(m) => m.len(),
            Self::Fast(m) => m.len(),
        }
    }
}

enum PinSet {
    Std(std::collections::HashSet<super::Handle>),
    Fast(std::collections::HashSet<super::Handle, PinBuildHasher>),
}

enum PinSetDrain<'a> {
    Std(std::collections::hash_set::Drain<'a, super::Handle>),
    Fast(std::collections::hash_set::Drain<'a, super::Handle>),
}

impl Iterator for PinSetDrain<'_> {
    type Item = super::Handle;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Std(d) => d.next(),
            Self::Fast(d) => d.next(),
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Std(d) => d.size_hint(),
            Self::Fast(d) => d.size_hint(),
        }
    }
}

impl Default for PinSet {
    fn default() -> Self {
        if metal_fast_pins() {
            Self::Fast(std::collections::HashSet::with_hasher(Default::default()))
        } else {
            Self::Std(std::collections::HashSet::new())
        }
    }
}

impl PinSet {
    #[inline]
    fn is_empty(&self) -> bool {
        match self {
            Self::Std(s) => s.is_empty(),
            Self::Fast(s) => s.is_empty(),
        }
    }

    #[inline]
    fn insert(&mut self, h: super::Handle) -> bool {
        match self {
            Self::Std(s) => s.insert(h),
            Self::Fast(s) => s.insert(h),
        }
    }

    #[inline]
    fn remove(&mut self, h: &super::Handle) -> bool {
        match self {
            Self::Std(s) => s.remove(h),
            Self::Fast(s) => s.remove(h),
        }
    }

    #[inline]
    fn drain(&mut self) -> PinSetDrain<'_> {
        match self {
            Self::Std(s) => PinSetDrain::Std(s.drain()),
            Self::Fast(s) => PinSetDrain::Fast(s.drain()),
        }
    }

    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::Std(s) => s.len(),
            Self::Fast(s) => s.len(),
        }
    }
}

/// Objects lists or in-flight submissions still name, under one lock so
/// `bury`, `Pins::drop` and `reap` cannot race between pin counts and the
/// buried set.
#[derive(Default)]
struct PinState {
    counts: PinCounts,
    buried: PinSet,
}

static PIN_STATE: Mutex<Option<PinState>> = Mutex::new(None);

/// The objects one recorded segment or in-flight submission names (wraps
/// and spans), each pinned once until dropped.
#[derive(Default)]
pub(crate) struct Pins {
    handles: PinSet,
    /// True if any `translate` / `translate_root_view` missed or crossed a gap
    /// during this `collecting` scope.
    pub(crate) had_miss: bool,
    /// mac: as `had_miss`, but for what heap slots show ([`of_slots`]).
    pub(crate) own_miss: bool,
    /// mac: the thread makes heap slots now ([`of_slots`]).
    slots: bool,
}

impl Pins {
    /// Merges pins already acquired in `other` into `self`, releasing
    /// duplicate pin counts.
    pub(crate) fn extend_from(&mut self, mut other: Pins) {
        self.had_miss |= other.had_miss;
        self.own_miss |= other.own_miss;
        if other.handles.is_empty() {
            return;
        }
        let mut duplicates = Vec::new();
        for h in other.handles.drain() {
            if !self.handles.insert(h) {
                duplicates.push(h);
            }
        }
        if !duplicates.is_empty() {
            unpin_handles(duplicates);
        }
    }
}

fn unpin_handles(handles: impl IntoIterator<Item = super::Handle>) {
    let mut to_grave = Vec::new();
    {
        let mut state = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = state.get_or_insert_with(PinState::default);
        for h in handles {
            if state.counts.dec_removed(&h) && state.buried.remove(&h) {
                to_grave.push(h);
            }
        }
    }
    if to_grave.is_empty() {
        return;
    }
    let frame = crate::frame::current();
    let mut grave = GRAVE.lock().unwrap_or_else(|e| e.into_inner());
    for h in to_grave {
        grave.push_back((frame, Gone::Object(h)));
    }
}

#[cfg(any(test, feature = "slotprobe"))]
impl Pins {
    /// The handles pinned, in order.
    pub(crate) fn handles(&self) -> Vec<super::Handle> {
        let mut all: Vec<super::Handle> = match &self.handles {
            PinSet::Std(s) => s.iter().copied().collect(),
            PinSet::Fast(s) => s.iter().copied().collect(),
        };
        all.sort_unstable();
        all
    }
}

impl Drop for Pins {
    fn drop(&mut self) {
        if !self.handles.is_empty() {
            unpin_handles(self.handles.drain());
        }
    }
}

thread_local! {
    /// Wraps `translate` pinned while a list records or resolves (`collecting`).
    static SINK: std::cell::RefCell<Option<Pins>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f`, returning with its result the wraps and spans `translate`
/// found and pinned meanwhile on this thread.
pub(crate) fn collecting<R>(f: impl FnOnce() -> R) -> (R, Pins) {
    let mut pins = Pins::default();
    let r = collecting_into(&mut pins, f);
    (r, pins)
}

/// Runs `f`, pinning wraps and spans `translate` finds directly into `pins`
/// so handles already pinned by the current segment skip `PIN_STATE` entirely.
pub(crate) fn collecting_into<R>(pins: &mut Pins, f: impl FnOnce() -> R) -> R {
    struct Guard<'a> {
        dst: &'a mut Pins,
        outer: Option<Pins>,
    }
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            if let Some(p) = SINK.with(|s| std::mem::replace(&mut *s.borrow_mut(), self.outer.take())) {
                *self.dst = p;
            }
        }
    }
    let taken = std::mem::take(pins);
    let outer = SINK.with(|s| s.borrow_mut().replace(taken));
    let _guard = Guard { dst: pins, outer };
    f()
}

fn note_miss() {
    SINK.with(|s| {
        if let Some(pins) = s.borrow_mut().as_mut() {
            pins.had_miss = true;
            pins.own_miss |= !pins.slots;
        }
    });
}

/// mac (`WINMAC_SLOT_LATE`): runs `f`, which makes heap slots: an address it does not find is what a slot shows, not one
/// that a command recorded meanwhile names ([`Pins::own_miss`]).
pub(crate) fn of_slots<R>(f: impl FnOnce() -> R) -> R {
    if crate::descriptor::metal::late_set() == crate::descriptor::metal::Late::Off {
        return f();
    }
    let slots = |on: bool| SINK.with(|s| s.borrow_mut().as_mut().map(|pins| std::mem::replace(&mut pins.slots, on)));
    let before = slots(true);
    let r = f();
    if let Some(before) = before {
        slots(before);
    }
    r
}

/// Returns `true` if this thread is currently inside [`collecting`] / [`collecting_into`].
#[inline]
pub(crate) fn is_collecting() -> bool {
    SINK.with(|s| s.borrow().is_some())
}

/// mac: pins `handle` as [`translate`] does when it finds it (a slot written from a kept buffer entry, which skips
/// the lookup).
pub(crate) fn pin(handle: super::Handle) {
    collect(handle);
}

fn collect(handle: super::Handle) {
    if handle == 0 {
        return;
    }
    SINK.with(|s| {
        if let Some(pins) = s.borrow_mut().as_mut()
            && pins.handles.insert(handle)
        {
            let mut state = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
            let state = state.get_or_insert_with(PinState::default);
            state.counts.inc(handle);
        }
    });
}

/// Each present's frame and the serial submitted by then, oldest first.
static PRESENTS: Mutex<VecDeque<(u64, u64)>> = Mutex::new(VecDeque::new());

/// Page-table ids removed from unmapped wraps whose GPU work has not yet
/// completed: freed once their submission token has finished on the GPU so no
/// in-flight shader can read a reused pair slot.
static DEFERRED_IDS: Mutex<VecDeque<(u64, Vec<u32>)>> = Mutex::new(VecDeque::new());

fn drain_deferred_ids() {
    super::queue::advance_finished_tokens();
    let mut ready = Vec::new();
    {
        let mut q = DEFERRED_IDS.lock().unwrap_or_else(|e| e.into_inner());
        while q.front().is_some_and(|(token, _)| super::queue::token_finished(*token)) {
            if let Some((_, ids)) = q.pop_front() {
                ready.extend(ids);
            }
        }
    }
    if !ready.is_empty() {
        super::pages::free_ids(&ready);
    }
}

/// The newest frame all of whose submitted work the GPU has run, as [`reap`]
/// last found it (0 before any has).
static FINISHED: AtomicU64 = AtomicU64::new(0);

/// The newest frame all of whose submitted work the GPU has run: what was
/// submitted in it or before it (an upload, say) has been done, and any list
/// that has not run yet was submitted after it.
pub(crate) fn finished_frame() -> u64 {
    FINISHED.load(Ordering::Relaxed)
}

/// Once a frame: releases what went [`GRAVE_FRAMES`] frames or more before
/// a frame whose submitted work the GPU has run (it runs frames behind:
/// waiting for all of it to be done, the grave never emptied).
pub(crate) fn reap(frame: u64, last_serial: u64) {
    // mac (`WINMAC_METAL_GOVERNOR`): the device's memory, looked at once a frame; past its target the pass runs
    // without waiting for its turn.
    let for_target = super::governor::look(frame);
    if (frame.is_multiple_of(15) || for_target) && frame > 0 {
        super::texture::evict_unused(frame);
    }
    let Some(m) = super::metal() else { return };
    let done = m.completed();
    drain_deferred_ids();
    // The newest present whose work has all run.
    let mut finished = None;
    {
        let mut presents = PRESENTS.lock().unwrap_or_else(|e| e.into_inner());
        presents.push_back((frame, last_serial));
        while presents.front().is_some_and(|&(_, serial)| serial <= done) {
            finished = presents.pop_front().map(|(f, _)| f);
        }
    }
    let Some(finished) = finished else { return };
    FINISHED.store(finished, Ordering::Relaxed);
    if cold_reap_on() && should_run_cold_reap(frame, COLD_REAP_DONE.load(Ordering::Acquire)) {
        reap_cold_steps(m, frame, false);
    } else if idle_wraps_on() && frame >= COLD_REAP_START_FRAME && frame.is_multiple_of(300)
        && super::governor::cache_pressure() {
        reap_cold_steps(m, frame, true);
    }
    let mut popped = Vec::new();
    {
        let mut grave = GRAVE.lock().unwrap_or_else(|e| e.into_inner());
        while grave.front().is_some_and(|&(at, _)| at + GRAVE_FRAMES <= finished) {
            if let Some((_, item)) = grave.pop_front() {
                popped.push(item);
            }
        }
    }
    if popped.is_empty() {
        return;
    }
    let mut objects = Vec::new();
    let mut memories = Vec::new();
    for item in popped {
        match item {
            Gone::Object(h) => objects.push(h),
            Gone::Memory(at) => memories.push(at),
        }
    }
    // Never release a handle that is still pinned; move it to `buried` so
    // it returns to the grave once its last pin drops.
    if !objects.is_empty() {
        let mut state = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = state.get_or_insert_with(PinState::default);
        objects.retain(|&h| {
            if state.counts.contains_key(&h) {
                state.buried.insert(h);
                false
            } else {
                true
            }
        });
    }
    if !objects.is_empty() {
        let mut seen = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(set) = seen.as_mut() {
            for &handle in &objects {
                set.remove(&handle);
            }
        }
    }
    for handle in objects {
        m.release(handle);
        release_mach_vm_handles(handle);
    }
    for at in memories {
        // SAFETY: memory of ours, no longer read.
        unsafe { windows_sys::Win32::System::Memory::VirtualFree(at as *mut _, 0, windows_sys::Win32::System::Memory::MEM_RELEASE) };
    }
}

/// Pure eligibility predicate for post-boot cold 32 MiB wrap-step reaping (`WINMAC_WRAP_COLD_REAP=1`).
fn is_cold_reap_candidate(
    w: &Wrap,
    resident_by_pages: bool,
    pinned: bool,
    has_span: bool,
    skipped: bool,
) -> bool {
    w.owned
        && w.base_offset == 0
        && (w.len == LAZY_STEP || w.len == lazy_step())
        && w.handle != 0
        && w.backing.is_none()
        && !w.touched.load(Ordering::Acquire)
        && w.lazy.load(Ordering::Acquire)
        && !resident_by_pages
        && !pinned
        && !has_span
        && !skipped
}

fn spans_overlap(spans: &BTreeMap<(usize, usize), Wrap>, at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    spans.range(..(end, 0)).any(|(&(s, l), _)| s.saturating_add(l) > at)
}

#[derive(Debug, PartialEq, Eq)]
enum ColdReapOutcome {
    Skipped,
    Reaped { old_handle: Handle },
    RestoredExposed,
}

/// Transitions a single verified cold 32 MiB `Wrap` at `at` from an eager unresident `MTLBuffer`
/// to an on-demand `LazyBacking` via atomic [`super::pages::replace_if_unexposed`], returning
/// the old `MTLBuffer` handle to bury outside `WRAPS`' lock. Must be called under
/// `BUILDING.write()` + `WRAPS.write()`.
fn transition_cold_step_in_map(
    map: &mut BTreeMap<usize, Wrap>,
    at: usize,
    expected_handle: Handle,
    expected_wrap_id: u64,
    has_span: bool,
    pinned: bool,
    resident_by_pages: bool,
) -> ColdReapOutcome {
    let Some(w) = map.get_mut(&at) else {
        return ColdReapOutcome::Skipped;
    };
    if w.handle != expected_handle
        || w.wrap_id != expected_wrap_id
        || !is_cold_reap_candidate(w, resident_by_pages, pinned, has_span, false)
    {
        return ColdReapOutcome::Skipped;
    }
    let backing = Arc::new(LazyBacking::new_cold_reaped(at, w.len));
    if let Some(id) = w.id
        && !super::pages::replace_if_unexposed(id, backing.clone())
    {
        // Concurrent `pages::cover` exposed a page of this step; `pages::replace_if_unexposed`
        // left `OWNERS` and every live view-heap table completely untouched (zero GPU zero-window).
        w.lazy.store(false, Ordering::Release);
        return ColdReapOutcome::RestoredExposed;
    }
    let old_handle = w.handle;
    w.handle = 0;
    w.gpu = 0;
    w.backing = Some(backing);
    w.lazy.store(true, Ordering::Release);
    ColdReapOutcome::Reaped { old_handle }
}

/// Scans up to [`COLD_REAP_BATCH_MAX`] untouched, unresident 32 MiB wrap steps, verifies each
/// outside all locks via `m.wrap_probe_single_vm` (`mach_vm_region_recurse`), and transitions
/// verified steps to `LazyBacking` under `BUILDING.write()` -> `WRAPS.write()`, burying their
/// old `MTLBuffer` handles outside all locks.
fn reap_cold_steps(m: &super::Metal, frame: u64, pressure_pass: bool) {
    if !pressure_pass && (COLD_REAP_DONE.load(Ordering::Acquire) || frame >= COLD_REAP_END_FRAME) {
        COLD_REAP_DONE.store(true, Ordering::Release);
        return;
    }
    let note_done = |batch_steps: usize| {
        if !pressure_pass && finish_cold_reap_sweep(batch_steps, frame, &COLD_REAP_EMPTY_STREAK, &COLD_REAP_DONE) {
            tracing::info!(
                frame,
                total_steps = COLD_REAP_STATS[0].load(Ordering::Relaxed),
                reaped_mib = COLD_REAP_STATS[1].load(Ordering::Relaxed) >> 20,
                probe_rejected = COLD_REAP_STATS[2].load(Ordering::Relaxed),
                rewrapped = COLD_REAP_STATS[3].load(Ordering::Relaxed),
                "WINMAC_WRAP_COLD_REAP: boot reap complete; auto-stopped (0 locks during gameplay)"
            );
        }
    };
    // Pass 1: read-only candidate scan (lock order: WRAPS -> SPANS -> PIN_STATE -> RESIDENT_BY_PAGES -> COLD_REAP_SKIPPED).
    let mut candidates: Vec<(usize, usize, Handle, u64)> = Vec::new();
    {
        let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
        let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
        let pins = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let res_pages = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner());
        let skipped = COLD_REAP_SKIPPED.lock().unwrap_or_else(|e| e.into_inner());
        for (&at, w) in map.iter() {
            let is_skipped = skipped.as_ref().is_some_and(|s| s.contains(&w.wrap_id));
            let is_res_pages = res_pages.as_ref().is_some_and(|s| s.contains(&w.handle));
            let is_pinned = pins.as_ref().is_some_and(|s| s.counts.contains_key(&w.handle));
            // The spans are looked through only for a step that is one otherwise.
            if is_cold_reap_candidate(w, is_res_pages, is_pinned, false, is_skipped) && !spans_overlap(&spans, at, w.len) {
                candidates.push((at, w.len, w.handle, w.wrap_id));
                if candidates.len() >= COLD_REAP_BATCH_MAX * (LAZY_STEP / lazy_step()) {
                    break;
                }
            }
        }
    }
    if candidates.is_empty() {
        note_done(0);
        return;
    }

    // Pass 2: probe Mach VM object homogeneity strictly outside all Rust locks.
    let mut verified: Vec<(usize, usize, Handle, u64)> = Vec::new();
    let mut rejected: Vec<u64> = Vec::new();
    for (at, len, handle, wrap_id) in candidates {
        if m.wrap_probe_single_vm(at as *const u8, len) {
            verified.push((at, len, handle, wrap_id));
        } else {
            rejected.push(wrap_id);
        }
    }
    if !rejected.is_empty() {
        COLD_REAP_STATS[2].fetch_add(rejected.len() as u64, Ordering::Relaxed);
        let mut skipped = COLD_REAP_SKIPPED.lock().unwrap_or_else(|e| e.into_inner());
        let set = skipped.get_or_insert_with(std::collections::HashSet::new);
        for wid in rejected {
            set.insert(wid);
        }
    }
    if verified.is_empty() {
        note_done(0);
        return;
    }

    // Pass 3: commit transitions under BUILDING.write() -> WRAPS.write().
    let mut to_bury: Vec<(Handle, usize)> = Vec::new();
    {
        let _building = BUILDING.write().unwrap_or_else(|e| e.into_inner());
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        for (at, len, expected_handle, expected_wrap_id) in verified {
            let has_span = {
                let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
                spans_overlap(&spans, at, len)
            };
            let pinned = {
                let pins = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
                pins.as_ref().is_some_and(|s| s.counts.contains_key(&expected_handle))
            };
            let resident_by_pages = {
                let res_pages = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner());
                res_pages.as_ref().is_some_and(|s| s.contains(&expected_handle))
            };
            if let ColdReapOutcome::Reaped { old_handle } = transition_cold_step_in_map(
                &mut map,
                at,
                expected_handle,
                expected_wrap_id,
                has_span,
                pinned,
                resident_by_pages,
            ) {
                to_bury.push((old_handle, len));
            }
        }
    }

    // Pass 4: bury old handles strictly outside all locks.
    if !to_bury.is_empty() {
        let mut batch_bytes = 0u64;
        for (h, len) in &to_bury {
            bury(*h);
            batch_bytes += *len as u64;
        }
        let total_steps = COLD_REAP_STATS[0].fetch_add(to_bury.len() as u64, Ordering::Relaxed) + to_bury.len() as u64;
        let total_bytes = COLD_REAP_STATS[1].fetch_add(batch_bytes, Ordering::Relaxed) + batch_bytes;
        tracing::info!(
            frame,
            batch_steps = to_bury.len(),
            total_steps,
            reaped_mib = total_bytes >> 20,
            probe_rejected = COLD_REAP_STATS[2].load(Ordering::Relaxed),
            rewrapped = COLD_REAP_STATS[3].load(Ordering::Relaxed),
            "WINMAC_WRAP_COLD_REAP: reaped untouched cold 32 MiB wrap steps"
        );
    }
    note_done(to_bury.len());
}

/// Waits for the GPU to finish the work submitted so far, however long it
/// takes: the title reuses unmapped pages for its own data, so work still
/// to run there would write over it. Stops early only once the GPU has failed
/// a command buffer since it began (a queue in an error state may not move),
/// and not at all with `WINMAC_M4_ERHOLUNG` ([`gives_up`]).
fn wait_for_gpu() {
    wait_for_serial(super::queue::pending_token());
}

/// Whether a wait that began after an error, `waited` ago, ends although the
/// GPU has not finished; `another`: one more error was counted meanwhile. Not
/// when the title goes on after an error (`WINMAC_M4_ERHOLUNG`): the GPU goes
/// on too and would write over the pages later. A submission that fails counts
/// as finished, and the bridge ends a process whose GPU stands still.
fn gives_up(goes_on: bool, another: bool, waited: std::time::Duration) -> bool {
    !goes_on && (another || waited > std::time::Duration::from_millis(200))
}

/// Waits until the GPU has finished submission token `token` (with the same
/// error-state bailout as [`wait_for_gpu`]).
pub(crate) fn wait_for_serial(token: u64) {
    if crate::rc_xmem() {
        let _ = wait_for_page_completion(token);
        return;
    }
    let Some(serial) = super::queue::serial_for_token(token) else { return };
    let Some(m) = super::metal() else { return };
    if m.completed() >= serial {
        super::queue::advance_finished_tokens();
        return;
    }
    let (started, errors, goes_on) = (std::time::Instant::now(), m.errors(), super::recovery::on());
    while m.completed() < serial {
        if m.errors() > 0 {
            // Once Metal enters an error state, encodeSignalEvent does not fire
            // on ignored command buffers even though completion handlers still
            // advance `m.completed()`. Avoid stalling 2 s per unmap.
            std::thread::sleep(std::time::Duration::from_millis(1));
            if gives_up(goes_on, m.errors() != errors, started.elapsed()) {
                break;
            }
            continue;
        }
        if m.wait(serial, std::time::Duration::from_secs(2)) >= serial {
            break;
        }
        if m.errors() != errors && !goes_on {
            break;
        }
        // A submission that never finishes holds this thread, and with it
        // The title, for good and without a word: say so while waiting.
        let waited = started.elapsed().as_secs();
        if waited >= 4 && waited % 10 < 2 {
            tracing::warn!(
                serial,
                completed = m.completed(),
                seconds = waited,
                "metal: an unmapping is still waiting for the GPU to finish a submission"
            );
        }
    }
    super::queue::advance_finished_tokens();
    let waited = started.elapsed();
    if waited > std::time::Duration::from_secs(2) {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 10 {
            tracing::warn!(ms = waited.as_secs_f64() * 1e3, "metal: an unmapping waited over 2 s for the GPU");
        }
    }
}

/// Call::Wait and the completion word are separate observations. A successful
/// wait can precede publication of the CPU word. A timeout alone proves nothing.
pub(crate) fn wait_for_page_completion(token: u64) -> bool {
    let Some(serial) = super::queue::serial_for_token(token) else {
        return super::queue::token_finished(token);
    };
    let Some(m) = super::metal() else { return false };
    if m.completed() >= serial {
        super::queue::advance_finished_tokens();
        return true;
    }
    let mut signalled = false;
    let (started, errors, goes_on) = (std::time::Instant::now(), m.errors(), super::recovery::on());
    while m.completed() < serial {
        if m.errors() > 0 {
            // Once Metal enters an error state, encodeSignalEvent does not fire
            // on ignored command buffers even though completion handlers still
            // advance `m.completed()`. Avoid stalling 2 s per unmap.
            std::thread::sleep(std::time::Duration::from_millis(1));
            if gives_up(goes_on, m.errors() != errors, started.elapsed()) {
                break;
            }
            continue;
        }
        if m.wait(serial, std::time::Duration::from_secs(2)) >= serial {
            signalled = true;
            break;
        }
        if m.errors() != errors && !goes_on {
            break;
        }
        // A submission that never finishes holds this thread, and with it
        // The title, for good and without a word: say so while waiting.
        let waited = started.elapsed().as_secs();
        if waited >= 4 && waited % 10 < 2 {
            tracing::warn!(
                serial,
                completed = m.completed(),
                seconds = waited,
                "metal: an unmapping is still waiting for the GPU to finish a submission"
            );
        }
    }
    super::queue::advance_finished_tokens();
    let waited = started.elapsed();
    if waited > std::time::Duration::from_secs(2) {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 10 {
            tracing::warn!(ms = waited.as_secs_f64() * 1e3, "metal: an unmapping waited over 2 s for the GPU");
        }
    }
    signalled || m.completed() >= serial
}

#[derive(Default)]
struct Removed {
    any_unmapped: bool,
    /// True if any removed wrap or span was ever handed out via `translate`
    /// or exposed in a page table, so in-flight GPU work may still access its
    /// physical pages or page-table id.
    needs_wait: bool,
    wraps: Vec<Wrap>,
    ids: Vec<u32>,
    views: Vec<Handle>,
}

impl Removed {
    fn is_empty(&self) -> bool {
        !self.any_unmapped && self.wraps.is_empty() && self.ids.is_empty() && self.views.is_empty()
    }
}

/// mac: GPU waits on unmapping title memory, for the frame summary: (waits,
/// ns waited). In a 2026-12-04 city run on a 24 GB M5 Pro there were none.
static UNMAP_WAITS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// (waits, ms waited) since the last call.
pub(crate) fn take_unmap_waits() -> (u64, f64) {
    (UNMAP_WAITS[0].swap(0, Ordering::Relaxed), UNMAP_WAITS[1].swap(0, Ordering::Relaxed) as f64 / 1e6)
}

fn finish_removed(removed: Removed) {
    // Wait for every command buffer submitted before removal only when a
    // removed wrap/span was ever exposed to GPU work (`translate` or page table).
    // Wraps that were never referenced by the GPU (e.g. CPU-detiled textures
    // and unused streaming pages) cannot be touched by in-flight commands.
    if removed.needs_wait {
        let started = std::time::Instant::now();
        wait_for_gpu();
        UNMAP_WAITS[0].fetch_add(1, Ordering::Relaxed);
        UNMAP_WAITS[1].fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
    super::pages::free_ids(&removed.ids);
    for v in removed.views {
        bury_view(v);
    }
    for w in &removed.wraps {
        bury_wrap(w);
    }
}

pub(crate) fn unwrap(at: usize, len: usize) {
    if super::metal().is_none() {
        return;
    }
    let removed = {
        let _building = BUILDING.write().unwrap_or_else(|e| e.into_inner());
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        let len = if len == 0 { whole(&map, at) } else { len };
        remove_in(&mut map, at, len)
    };
    if !removed.is_empty() {
        // The title gives the pages to other data once its unmapping returns:
        // remove first so no newly submitted work can resolve them, then drain
        // everything already submitted before returning.
        finish_removed(removed);
    }
}

/// Unmaps a physical-section-backed view without draining the GPU pipeline:
/// its backing `MetalPhysicalHeap` buffer stays live and resident until freed,
/// page-table ids are deferred until in-flight work finishes, and the caller
/// records the returned serial so any later reuse of the same physical page
/// waits only if that serial is still running.
pub(crate) fn unwrap_deferred(at: usize, len: usize) -> Option<u64> {
    super::metal()?;
    let removed = {
        let _building = BUILDING.write().unwrap_or_else(|e| e.into_inner());
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        let len = if len == 0 { whole(&map, at) } else { len };
        remove_in(&mut map, at, len)
    };
    finish_deferred(removed)
}

/// `WINMAC_METAL_UNMAP_BATCH=1` (off unless set). An
/// `XMemUnmap` over many physical-page views (the title's GPU heaps are mapped
/// one 64 KiB view at a time) released each view by itself, taking
/// [`BUILDING`], the wraps and the spans for writing once a view; every heap
/// slot built on a recording thread and every submission reads `BUILDING`.
/// With the switch the views of one unmap are joined into runs and released
/// in one hold of the three ([`unwrap_deferred_batch`]).
pub(crate) fn unmap_batch() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_UNMAP_BATCH");
        if on {
            tracing::info!("WINMAC_METAL_UNMAP_BATCH=1: the views of one unmap are released in one hold of the slot builders' lock");
        }
        on
    })
}

/// The ranges `(start, length)` sorted and joined where they touch or
/// overlap; a length of 0 counts as 1.
fn coalesce_ranges(ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut intervals: Vec<(usize, usize)> = ranges
        .iter()
        .filter_map(|&(at, len)| {
            let end = at.saturating_add(len.max(1));
            (end > at).then_some((at, end))
        })
        .collect();
    intervals.sort_unstable_by_key(|&(s, _)| s);
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(intervals.len());
    for (s, e) in intervals {
        match merged.last_mut() {
            Some((_, last_e)) if s <= *last_e => *last_e = (*last_e).max(e),
            _ => merged.push((s, e)),
        }
    }
    merged.into_iter().map(|(s, e)| (s, e - s)).collect()
}

/// [`unwrap_deferred`] of every range of `ranges` (each with its length) in
/// one hold of `BUILDING`, the wraps and the spans: the serial to wait for
/// if any of them needs one.
pub(crate) fn unwrap_deferred_batch(ranges: &[(usize, usize)]) -> Option<u64> {
    if let [(at, len)] = *ranges {
        return unwrap_deferred(at, len);
    }
    if ranges.is_empty() {
        return None;
    }
    super::metal()?;
    let runs = coalesce_ranges(ranges);
    let removed = {
        let _building = BUILDING.write().unwrap_or_else(|e| e.into_inner());
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        remove_ranges_in(&mut map, &runs)
    };
    finish_deferred(removed)
}

/// What [`unwrap_deferred`] does with what it took out, outside the locks:
/// the serial to wait for, if in-flight GPU work may still use any of it.
fn finish_deferred(removed: Removed) -> Option<u64> {
    if removed.is_empty() {
        return None;
    }
    let wait_token = if removed.needs_wait {
        // Lock-free FIFO token: never stalls the streaming thread on `flush_submits()`.
        let token = super::queue::pending_token();
        if super::queue::token_finished(token) {
            super::pages::free_ids(&removed.ids);
            None
        } else {
            if !removed.ids.is_empty() {
                DEFERRED_IDS.lock().unwrap_or_else(|e| e.into_inner()).push_back((token, removed.ids));
            }
            Some(token)
        }
    } else {
        super::pages::free_ids(&removed.ids);
        None
    };
    for v in removed.views {
        bury_view(v);
    }
    for w in &removed.wraps {
        bury_wrap(w);
    }
    wait_token
}

/// What a release that names only the start `at` releases: the commit
/// wrapped as steps that began there (which is forgotten), else the wrap
/// starting there.
fn whole(map: &BTreeMap<usize, Wrap>, at: usize) -> usize {
    SPLIT.lock().unwrap_or_else(|e| e.into_inner()).remove(&at).unwrap_or_else(|| map.get(&at).map_or(1, |w| w.len))
}

fn remove_in(map: &mut BTreeMap<usize, Wrap>, at: usize, len: usize) -> Removed {
    remove_ranges_in(map, &[(at, len)])
}

/// [`remove_in`] of every range `(start, length)` of `ranges`, in their
/// order, the spans' lock taken once.
fn remove_ranges_in(map: &mut BTreeMap<usize, Wrap>, ranges: &[(usize, usize)]) -> Removed {
    let mut removed = Removed::default();
    // Spans over any of it go first (with their typed views).
    {
        let mut spans = SPANS.write().unwrap_or_else(|e| e.into_inner());
        for &(at, len) in ranges {
            let end = at.saturating_add(len.max(1));
            let gone: Vec<(usize, usize)> = spans.range(..(end, 0)).filter(|&(&(s, l), _)| s + l > at).map(|(&k, _)| k).collect();
            for key in gone {
                if let Some(w) = spans.remove(&key) {
                    removed.any_unmapped = true;
                    removed.needs_wait = true;
                    if let Some(id) = w.id
                        && super::pages::unmap_pair(id)
                    {
                        removed.ids.push(id);
                    }
                    removed.views.extend(crate::descriptor::metal::wrap_gone(w.wrap_id));
                    if w.owned {
                        super::one_address::shown_once(w.wrap_id);
                        removed.wraps.push(w);
                    }
                }
            }
        }
    }
    for &(at, len) in ranges {
        // Wraps never overlap: walking back from the end, the ones that reach
        // past `at` come first, and the first that ends before it ends the run.
        let end = at.saturating_add(len);
        let overlapping: Vec<usize> =
            map.range(..end).rev().take_while(|&(&start, w)| start + w.len > at).map(|(&start, _)| start).collect();
        for start in overlapping {
            if let Some(w) = map.remove(&start) {
                removed.any_unmapped = true;
                let mut exposed = false;
                if let Some(id) = w.id {
                    let left = &*map;
                    let (live, was_exposed) =
                        super::pages::unmap(id, start as u64, w.len as u64, |lo, hi| most_of(left, lo as usize, hi as usize));
                    if live {
                        removed.ids.push(id);
                    }
                    exposed = was_exposed;
                }
                let views = crate::descriptor::metal::wrap_gone(w.wrap_id);
                let touched = w.is_gpu_touched();
                if touched || exposed || !views.is_empty() {
                    removed.needs_wait = true;
                }
                removed.views.extend(views);
                let w_len = w.len;
                let w_wid = w.wrap_id;
                if w.owned {
                    super::one_address::shown_once(w_wid);
                    removed.wraps.push(w);
                }
                if cold_reap_on() || idle_wraps_on() {
                    let mut skipped = COLD_REAP_SKIPPED.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(set) = skipped.as_mut() {
                        set.remove(&w_wid);
                    }
                }
                WRAPPED.fetch_sub(w_len as u64, Ordering::Relaxed);
            }
        }
    }
    if removed.needs_wait {
        MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
    }
    removed
}

/// The wrap holding most of `[lo, hi)`: its page-table id and the bytes it
/// holds there.
fn most_of(map: &BTreeMap<usize, Wrap>, lo: usize, hi: usize) -> Option<(u32, u32)> {
    map.range(..hi)
        .rev()
        .take_while(|&(&start, w)| start + w.len > lo)
        .filter_map(|(&start, w)| Some((w.id?, ((start + w.len).min(hi) - start.max(lo)) as u32)))
        .max_by_key(|&(_, bytes)| bytes)
}

/// (bytes wrapped now, wraps, wraps refused, ranges past their wrap,
/// lookups outside every wrap) so far.
/// mac: objects waiting for release, for the frame summary: (pinned by a
/// list or submission, gone but still pinned, in the grave). Buried or grave
/// counts that only grow mean objects are never released.
pub(crate) fn held() -> (usize, usize, usize) {
    let (pinned, buried) = PIN_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or((0, 0), |s| (s.counts.len(), s.buried.len()));
    (pinned, buried, GRAVE.lock().unwrap_or_else(|e| e.into_inner()).len())
}

/// mac: what is wrapped now, as (count, bytes): buffers of their own over
/// title memory, slices of a physical section's buffer, and spans that are
/// buffers of their own over views of sections (the same pages a second
/// time). For the line `WINMAC_METAL_HITCH_MS` adds to the frame summary.
pub(crate) fn wrapped_by_kind() -> [(usize, usize); 4] {
    let mut kinds = [(0, 0); 4];
    for w in WRAPS.read().unwrap_or_else(|e| e.into_inner()).values() {
        let kind = usize::from(!w.owned);
        kinds[kind] = (kinds[kind].0 + 1, kinds[kind].1 + w.len);
    }
    for w in SPANS.read().unwrap_or_else(|e| e.into_inner()).values() {
        let kind = if w.owned { 2 } else { 3 };
        kinds[kind] = (kinds[kind].0 + 1, kinds[kind].1 + w.len);
    }
    kinds
}

/// mac: the title memory wrapped as buffers of their own, (address, bytes).
pub(crate) fn own_ranges() -> Vec<(usize, usize)> {
    WRAPS.read().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, w)| w.owned).map(|(&at, w)| (at, w.len)).collect()
}

/// mac, diagnostics (`WINMAC_METAL_ZERO_SCAN=2`): every 1500 frames from frame 2500 on, how much of the title memory that
/// is wired for the GPU in buffers of its own is zero, most of it never written (a wired page exists, touched or not), and
/// how much of that would not be wired in smaller steps: the zero blocks of 1, 4, 8 and 16 MiB. Only resident wraps are
/// read, whose pages exist already, so the reading makes none.
fn resident_zero_scan(frame: u64) {
    static NEXT: AtomicU64 = AtomicU64::new(2500);
    static BUSY: AtomicBool = AtomicBool::new(false);
    if frame < NEXT.load(Ordering::Relaxed) || BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    NEXT.store(frame + 1500, Ordering::Relaxed);
    let split: Vec<(usize, usize)> =
        SPLIT.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(&at, &len)| (at, at + len)).collect();
    // Steps resident because a page of theirs was named in the page tables, no list handed them.
    let named = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    // Address, bytes, whether it is a step of a large commit, whether GPU work was handed it.
    let wraps: Vec<(usize, usize, bool, bool)> = WRAPS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(_, w)| w.owned && w.current_handle().is_some_and(|h| !w.is_lazy_unresident() || named.contains(&h)))
        .map(|(&at, w)| (at, w.len, split.iter().any(|&(from, to)| at >= from && at < to), w.touched.load(Ordering::Relaxed)))
        .collect();
    let scan = move || {
        const HOST_PAGE: usize = 16 << 10;
        const MIB: usize = 1 << 20;
        let mut page = vec![0u8; HOST_PAGE];
        let kinds = [
            ("steps of large commits, handed to lists", true, true),
            ("steps of large commits, named in the page tables only", true, false),
            ("smaller commits, handed to lists", false, true),
            ("smaller commits, handed to no list", false, false),
        ];
        for (name, step, used) in kinds {
            let began = std::time::Instant::now();
            let (mut count, mut bytes, mut zero, mut unread, mut blocks) = (0usize, 0usize, 0usize, 0usize, [0usize; 4]);
            for &(at, len, ..) in wraps.iter().filter(|w| (w.2, w.3) == (step, used)) {
                count += 1;
                bytes += len;
                let mut clear = Vec::with_capacity(len.div_ceil(MIB));
                for from in (0..len).step_by(MIB) {
                    let mut all = true;
                    for offset in (from..(from + MIB).min(len)).step_by(HOST_PAGE) {
                        let read = crate::host::read_into((at + offset) as *const u8, &mut page);
                        if read && page.iter().all(|&b| b == 0) {
                            zero += HOST_PAGE;
                        } else {
                            all = false;
                            unread += if read { 0 } else { HOST_PAGE };
                        }
                    }
                    clear.push(all);
                }
                for (sum, size) in blocks.iter_mut().zip([1, 4, 8, 16]) {
                    *sum += clear.chunks_exact(size).filter(|c| c.iter().all(|&z| z)).count() * size;
                }
            }
            tracing::info!(
                frame,
                count,
                mib = bytes / MIB,
                zero_mib = zero / MIB,
                unread_mib = unread / MIB,
                zero_mib_in_blocks_of_1_4_8_16_mib = ?blocks,
                seconds = format_args!("{:.1}", began.elapsed().as_secs_f64()),
                "metal zero scan (WINMAC_METAL_ZERO_SCAN=2): resident wraps of title memory, {name}"
            );
        }
        BUSY.store(false, Ordering::Relaxed);
    };
    if std::thread::Builder::new().name("winmac zero scan".into()).spawn(scan).is_err() {
        BUSY.store(false, Ordering::Relaxed);
    }
}

/// mac, diagnostics (`WINMAC_METAL_ZERO_SCAN=1`, off unless set): once, late
/// in a run, how much of the title memory that is wired for the GPU has
/// never been written: 16 KiB pages that are all zero, in the physical
/// sections and in the wraps that are buffers of their own. Both are wired
/// whole, touched or not. Read through the kernel, on a thread of its own.
pub(crate) fn zero_scan(frame: u64) {
    static RESIDENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *RESIDENT.get_or_init(|| std::env::var("WINMAC_METAL_ZERO_SCAN").as_deref() == Ok("2")) {
        return resident_zero_scan(frame);
    }
    static DONE: AtomicBool = AtomicBool::new(false);
    if frame < 2500 || std::env::var_os("WINMAC_METAL_ZERO_SCAN").is_none() || DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let sections = crate::alias::metal_physical_ranges();
    let own = own_ranges();
    let _ = std::thread::Builder::new().name("winmac zero scan".into()).spawn(move || {
        const HOST_PAGE: usize = 16 << 10;
        let count = |ranges: &[(usize, usize)]| {
            let mut page = vec![0u8; HOST_PAGE];
            let (mut pages, mut zero, mut unread) = (0u64, 0u64, 0u64);
            for &(at, len) in ranges {
                for offset in (0..len).step_by(HOST_PAGE) {
                    pages += 1;
                    if !crate::host::read_into((at + offset) as *const u8, &mut page) {
                        unread += 1;
                    } else if page.iter().all(|&b| b == 0) {
                        zero += 1;
                    }
                }
            }
            (pages, zero, unread)
        };
        let mib = |pages: u64| pages * HOST_PAGE as u64 >> 20;
        for (name, ranges) in [("the physical sections", &sections), ("wraps that are buffers of their own", &own)] {
            let began = std::time::Instant::now();
            let (pages, zero, unread) = count(ranges);
            tracing::info!(
                frame,
                ranges = ranges.len(),
                mib = mib(pages),
                zero_mib = mib(zero),
                unread_mib = mib(unread),
                seconds = format_args!("{:.1}", began.elapsed().as_secs_f64()),
                "metal zero scan (WINMAC_METAL_ZERO_SCAN): pages that are all zero in {name}"
            );
        }
        // The larger wraps one by one: which commits are mostly untouched.
        let mut large: Vec<(usize, usize)> = own.iter().copied().filter(|&(_, len)| len >= 64 << 20).collect();
        large.sort_by_key(|&(_, len)| std::cmp::Reverse(len));
        for (at, len) in large.into_iter().take(12) {
            let (pages, zero, unread) = count(&[(at, len)]);
            // Where the written pages lie: MiB written in each 32 MiB of the wrap.
            let map: Vec<String> = (0..len)
                .step_by(32 << 20)
                .map(|offset| {
                    let (pages, zero, unread) = count(&[(at + offset, (len - offset).min(32 << 20))]);
                    mib(pages - zero - unread).to_string()
                })
                .collect();
            tracing::info!(
                at = format_args!("{at:#x}"),
                mib = mib(pages),
                zero_mib = mib(zero),
                unread_mib = mib(unread),
                written_by_32_mib = map.join(" "),
                "metal zero scan: one wrap of its own"
            );
        }
        for &(at, len) in &sections {
            let map: Vec<String> = (0..len)
                .step_by(32 << 20)
                .map(|offset| {
                    let (pages, zero, unread) = count(&[(at + offset, (len - offset).min(32 << 20))]);
                    mib(pages - zero - unread).to_string()
                })
                .collect();
            tracing::info!(mib = len >> 20, written_by_32_mib = map.join(" "), "metal zero scan: one physical section");
        }
    });
}

pub(crate) fn counts() -> (u64, usize, u64, u64, u64) {
    let wraps = WRAPS.read().unwrap_or_else(|e| e.into_inner()).len();
    (
        WRAPPED.load(Ordering::Relaxed),
        wraps,
        REFUSED.load(Ordering::Relaxed),
        CROSSINGS.load(Ordering::Relaxed),
        MISSES.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_after_an_error_is_cut_short_unless_the_title_goes_on() {
        let ms = std::time::Duration::from_millis;
        assert!(!gives_up(false, false, ms(200)) && gives_up(false, false, ms(201)) && gives_up(false, true, ms(0)));
        assert!(!gives_up(true, false, ms(60_000)) && !gives_up(true, true, ms(60_000)));
    }

    /// `WINMAC_METAL_LAZY_STEP_MB`: powers of two up to 32, anything else the 32 there always were; the steps cover a commit
    /// without a gap, and as many bytes lie in the ones a range touches as the range needs, rounded to their length.
    #[test]
    fn the_steps_of_a_large_commit_cover_it_whatever_their_length() {
        for (asked, mib) in [(None, 32), (Some("4"), 4), (Some(" 1 "), 1), (Some("32"), 32), (Some("0"), 32), (Some("3"), 32), (Some("64"), 32), (Some("x"), 32)] {
            assert_eq!(lazy_step_of(asked), mib << 20, "{asked:?}");
        }
        let (at, len) = (0x40_0001_0000usize, (201 << 20) + 0x1_0000);
        let old: Vec<(usize, usize)> =
            (at..at + len).step_by(LAZY_STEP).map(|from| (from, (at + len - from).min(LAZY_STEP))).collect();
        assert_eq!(steps_of_commit(at, len, LAZY_STEP).collect::<Vec<_>>(), old);
        for mib in [1usize, 2, 4, 8, 16, 32] {
            let steps: Vec<(usize, usize)> = steps_of_commit(at, len, mib << 20).collect();
            assert_eq!((steps[0].0, steps.iter().map(|s| s.1).sum::<usize>()), (at, len));
            assert!(steps.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0));
            // 1.75 MiB across an edge of 32 MiB: two steps, 64 MiB with the old length.
            let (from, bytes) = (at + LAZY_STEP - (1 << 20), 0x1c_0000);
            let held: usize = steps.iter().filter(|s| s.0 < from + bytes && s.0 + s.1 > from).map(|s| s.1).sum();
            assert_eq!(held, if mib == 1 { 2 << 20 } else { 2 * mib << 20 }, "{mib}");
        }
    }

    fn map(wraps: &[(usize, usize, u64)]) -> BTreeMap<usize, Wrap> {
        wraps
            .iter()
            .map(|&(at, len, gpu)| {
                (
                    at,
                    Wrap {
                        len,
                        handle: at as u64,
                        base_offset: 0,
                        gpu,
                        id: Some(at as u32 >> 16),
                        wrap_id: at as u64,
                        owned: true,
                        touched: AtomicBool::new(false),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(false),
                    },
                )
            })
            .collect()
    }

    /// The views of one unmap are joined into runs.
    #[test]
    fn ranges_that_touch_or_overlap_are_joined() {
        let out = coalesce_ranges(&[
            (0x3_0000, 0x1_0000),
            (0x1_0000, 0x1_0000),
            (0x2_0000, 0x1_0000),
            (0x8_0000, 0x2_0000),
            (0x9_0000, 0x2_0000),
        ]);
        assert_eq!(out, vec![(0x1_0000, 0x3_0000), (0x8_0000, 0x3_0000)]);
        assert_eq!(coalesce_ranges(&[(0x5_0000, 0)]), vec![(0x5_0000, 1)], "a length of 0 counts as 1");
        assert_eq!(coalesce_ranges(&[(usize::MAX, 0x1_0000)]), vec![], "nothing past the address space");
        assert!(coalesce_ranges(&[]).is_empty());
    }

    #[test]
    fn an_address_finds_its_wrap_its_offset_and_what_is_left() {
        let m = map(&[(0x1_0000, 0x2_0000, 0x9000_0000), (0x5_0000, 0x1_0000, 0x7000_0000)]);
        assert_eq!(
            find(&m, 0x1_8000),
            Some(Place {
                handle: 0x1_0000,
                offset: 0x8000,
                wrap_offset: 0x8000,
                gpu: 0x9000_8000,
                left: 0x1_8000,
                id: Some(1),
                wrap_id: 0x1_0000,
            })
        );
        assert_eq!(find(&m, 0x5_0000).map(|p| p.gpu), Some(0x7000_0000));
        assert_eq!(find(&m, 0x3_0000), None, "past the first wrap's end");
        assert_eq!(find(&m, 0x8000), None, "before every wrap");
    }

    #[test]
    fn a_page_goes_to_the_wrap_holding_most_of_it() {
        let m = map(&[(0x1_0000, 0x1_8000, 0), (0x2_c000, 0x4000, 0), (0x3_0000, 0x1_0000, 0)]);
        assert_eq!(most_of(&m, 0x2_0000, 0x3_0000), Some((0x1, 0x8000)), "32 KiB of the page beats 16 KiB");
        assert_eq!(most_of(&m, 0x3_0000, 0x4_0000), Some((0x3, 0x1_0000)));
        assert_eq!(most_of(&m, 0x5_0000, 0x6_0000), None);
    }

    #[test]
    fn wraps_cover_handles_single_and_contiguous_wraps_without_touching() {
        let m = map(&[
            (0x10_0000, 0x1_0000, 0),
            (0x11_0000, 0x1_0000, 0),
            (0x12_0000, 0x1_0000, 0),
            (0x14_0000, 0x1_0000, 0),
        ]);
        assert!(wraps_cover(&m, 0x0, 0));
        assert!(wraps_cover(&m, 0x10_0000, 0x1_0000), "exact single wrap");
        assert!(wraps_cover(&m, 0x10_4000, 0x8000), "sub-slice inside single wrap");
        assert!(wraps_cover(&m, 0x10_4000, 0x2_8000), "contiguous 3-wrap run");
        assert!(!wraps_cover(&m, 0x0f_fff0, 0x20), "starts before first wrap");
        assert!(!wraps_cover(&m, 0x12_0000, 0x2_0000), "crosses unmapped 64 KiB gap at 0x13_0000");
        assert!(!wraps_cover(&m, 0x14_0000, 0x1_0001), "extends 1 byte past last wrap");
        assert!(!wraps_cover(&m, usize::MAX - 7, 16), "overflow rejected");
        for w in m.values() {
            assert!(!w.touched.load(Ordering::Relaxed), "CPU wrap probe must not mark wrap GPU-touched");
        }
    }

    #[test]
    fn with_wrapped_ptr_reads_live_wrapped_bytes_and_misses_once_removed() {
        let buf = Box::new([0x5au8; 4096]);
        let base = buf.as_ptr() as usize;
        {
            let _b = BUILDING.write().unwrap_or_else(|e| e.into_inner());
            let mut wraps = WRAPS.write().unwrap_or_else(|e| e.into_inner());
            wraps.insert(
                base,
                Wrap {
                    len: 2048,
                    handle: 0,
                    base_offset: 0,
                    gpu: 0,
                    id: None,
                    wrap_id: 0,
                    owned: false,
                    touched: AtomicBool::new(false),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(false),
                },
            );
            wraps.insert(
                base + 2048,
                Wrap {
                    len: 2048,
                    handle: 0,
                    base_offset: 2048,
                    gpu: 0,
                    id: None,
                    wrap_id: 0,
                    owned: false,
                    touched: AtomicBool::new(false),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(false),
                },
            );
        }
        let got = with_wrapped_ptr(base + 1024, 2048, |ptr, n| {
            assert_eq!(n, 2048);
            // SAFETY: `[base + 1024, base + 3072)` lies inside `buf`.
            unsafe { ptr.add(1024).cast::<u64>().read_unaligned() }
        });
        assert_eq!(got, Some(0x5a5a_5a5a_5a5a_5a5a));
        assert!(with_wrapped_ptr(base + 2048, 2049, |_, _| ()).is_none());

        {
            let _b = BUILDING.write().unwrap_or_else(|e| e.into_inner());
            let mut wraps = WRAPS.write().unwrap_or_else(|e| e.into_inner());
            wraps.remove(&base);
            wraps.remove(&(base + 2048));
        }
        assert!(with_wrapped_ptr(base, 64, |_, _| ()).is_none());
        drop(buf);
    }

    #[test]
    fn a_longer_span_from_the_same_start_does_not_orphan_the_shorter_one() {
        let name = "a_longer_span_from_the_same_start_does_not_orphan_the_shorter_one";
        if super::super::metal().is_none() {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: three contiguous 64 KiB pages we wrap separately.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 3 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        for k in 0..3 {
            wrap(base + (k << 16), 1 << 16);
        }
        let short = translate(base as u64, 2 << 16).expect("2-page span");
        let long = translate(base as u64, 3 << 16).expect("3-page span");
        assert_ne!(short.handle, long.handle, "longer range made a second span");
        {
            let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
            assert!(spans.contains_key(&(base, 2 << 16)), "shorter span stays tracked");
            assert!(spans.contains_key(&(base, 3 << 16)), "longer span is tracked");
        }
        unwrap(base, 3 << 16);
        {
            let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
            assert!(!spans.contains_key(&(base, 2 << 16)), "shorter span removed on unwrap");
            assert!(!spans.contains_key(&(base, 3 << 16)), "longer span removed on unwrap");
        }
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    /// A list's index buffer over two wraps, drawn from an index on that lies in the second: looked up again it is in that
    /// wrap's own buffer, and where it was recorded it is shown until the span goes. So is a root view another span has too.
    #[test]
    fn an_address_is_shown_where_it_was_recorded_until_that_goes() {
        let name = "an_address_is_shown_where_it_was_recorded_until_that_goes";
        if super::super::metal().is_none() {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: three contiguous 64 KiB pages we wrap separately.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 3 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        for k in 0..3 {
            wrap(base + (k << 16), 1 << 16);
        }
        let (buffer, skip) = (base as u64 + 0x100, 0x1_0000u64);
        let place = translate(buffer, 0x1_8000).expect("a span");
        let mut stream = super::super::Stream::default();
        stream.fill(place.handle, place.offset + skip, 0x8000, 0);
        stream.fix_place(0, 1, buffer + skip, 0x8000);
        let (words, bytes) = stream.resolved(|va, len, _| resolve(va, len)).expect("the second page's wrap has it whole");
        assert_eq!(stream.first_gone(&words, &bytes, shown), None);
        // (The place of a byte beside it is not its place.)
        assert!(shown(buffer + skip, &|p| (p.0, p.1) == (place.handle, place.offset + skip)));
        assert!(!shown(buffer + skip + 1, &|p| (p.0, p.1) == (place.handle, place.offset + skip)));
        // The first page goes, and the span with it: the second page's wrap stands.
        unwrap(base, 1 << 16);
        assert!(translate(buffer + skip, 0x8000).is_some());
        let gone = stream.first_gone(&words, &bytes, shown).expect("gone");
        assert_eq!((gone.0, gone.1, gone.2[0]), (buffer + skip, 0x8000, [place.handle, place.offset + skip]));
        unwrap(base + (1 << 16), 2 << 16);
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn metal_physical_heap_remaps_slices_coalesces_virtual_spans_and_isolates_unmaps() {
        let name = "metal_physical_heap_remaps_slices_coalesces_virtual_spans_and_isolates_unmaps";
        let Some(m) = super::super::metal() else {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        };
        if !crate::watch::rosetta() {
            println!("SKIPPED {name}: requires Rosetta mach_vm_remap");
            return;
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        const PAGE: usize = 64 << 10;
        let heap = crate::alias::MetalPhysicalHeap::new(4 * PAGE).expect("MetalPhysicalHeap");
        // SAFETY: fresh 4-page VA range to remap onto `heap`.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 4 * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        // SAFETY: fresh output buffer to receive GPU blit.
        let dst = unsafe { VirtualAlloc(std::ptr::null(), 4 * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(dst, 0);
        wrap(dst, 4 * PAGE);

        for k in 0..4 {
            // SAFETY: `base + k * PAGE` is our committed view, `heap` outlives it.
            assert!(unsafe { heap.alias_view(base + k * PAGE, k * PAGE, PAGE) }, "alias_view page {k}");
            let (handle, off, gpu) = heap.slice(k * PAGE);
            wrap_slice(base + k * PAGE, PAGE, handle, off, gpu);
            // Write distinct sentinel into each page through title VA.
            // SAFETY: inside `base`.
            unsafe { ((base + k * PAGE) as *mut u32).write_volatile(0xa500_0000 | k as u32) };
        }

        // Translating across all 4 contiguous slices of one section must coalesce
        // into a virtual span without creating a new Metal buffer wrap.
        let whole = translate(base as u64, (4 * PAGE) as u64).expect("coalesced virtual span");
        assert!(
            SPANS.read().unwrap().get(&(base, 4 * PAGE)).is_some_and(|w| !w.owned),
            "virtual span must not create an owned Metal span"
        );
        let (sec_handle, _, sec_gpu) = heap.slice(0);
        assert_eq!(whole.handle, sec_handle);
        assert_eq!(whole.offset, 0);
        assert_eq!(whole.gpu, sec_gpu);
        assert_eq!(whole.left, 4 * PAGE);

        // GPU blit from the coalesced virtual span must see CPU writes across all 4 pages.
        let dst_place = translate(dst as u64, (4 * PAGE) as u64).expect("dst wrap");
        let mut s = super::super::Stream::default();
        s.copy((whole.handle, whole.offset), (dst_place.handle, dst_place.offset), (4 * PAGE) as u64);
        let serial = m.submit(&mut s).expect("submit blit");
        assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial);
        for k in 0..4 {
            // SAFETY: inside `dst`, GPU finished.
            let got = unsafe { ((dst + k * PAGE) as *const u32).read_volatile() };
            assert_eq!(got, 0xa500_0000 | k as u32, "page {k} GPU readback mismatch");
        }

        // Unmapping page 0 must remove page 0 and the virtual span, while leaving
        // page 1..3 intact and still readable on the GPU.
        let p1_before = translate((base + PAGE) as u64, PAGE as u64).expect("page 1 before");
        unwrap(base, PAGE);
        assert!(translate(base as u64, PAGE as u64).is_none(), "page 0 unmapped");
        let p1_after = translate((base + PAGE) as u64, PAGE as u64).expect("page 1 stays mapped");
        assert_eq!(p1_after.wrap_id, p1_before.wrap_id, "page 1 wrap_id preserved");
        assert_eq!(p1_after.offset, PAGE as u64);
        assert_eq!(p1_after.wrap_offset, 0, "slice wrap_offset is relative to slice start, not section");

        // Detaching page 0 via `metal_detach_view` replaces it with zeroed private
        // pages without disturbing the backing Metal heap or sibling page 1.
        // SAFETY: `base..base + PAGE` is inside our committed allocation.
        assert!(unsafe { crate::alias::metal_detach_view(base, PAGE) }, "metal_detach_view");
        // SAFETY: `base`, `base + PAGE`, and `heap.cpu_address()` are live readable memory.
        unsafe {
            assert_eq!((base as *const u32).read_volatile(), 0, "detached page is zeroed");
            (base as *mut u32).write_volatile(0xdead_beef);
            assert_eq!((heap.cpu_address() as *const u32).read_volatile(), 0xa500_0000, "heap isolated after detach");
            assert_eq!(((base + PAGE) as *const u32).read_volatile(), 0xa500_0001, "sibling page still aliased");
        }

        unwrap(base + PAGE, 3 * PAGE);
        unwrap(dst, 4 * PAGE);
        drop(heap);
        // SAFETY: ours, no longer used.
        unsafe {
            VirtualFree(base as *mut _, 0, MEM_RELEASE);
            VirtualFree(dst as *mut _, 0, MEM_RELEASE);
        }
    }

    /// Two pages of a section that do not follow each other in it, seen side by side: a span over them is a buffer of its own,
    /// so both pages have a second address then, also where the title sees one of them alone. A third page never has.
    #[test]
    fn a_page_under_a_span_of_its_own_has_two_addresses_wherever_the_title_sees_it() {
        use super::super::one_address::{changed, on, why};
        let name = "a_page_under_a_span_of_its_own_has_two_addresses_wherever_the_title_sees_it";
        if super::super::metal().is_none() || !crate::watch::rosetta() {
            println!("SKIPPED {name}: no Metal bridge, or no Rosetta mach_vm_remap");
            return;
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        const PAGE: usize = 64 << 10;
        let heap = crate::alias::MetalPhysicalHeap::new(4 * PAGE).expect("MetalPhysicalHeap");
        // SAFETY: fresh pages to remap onto `heap`.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 8 * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        let show = |view: usize, page: usize| {
            // SAFETY: `base + view * PAGE` is our committed view, `heap` outlives it.
            assert!(unsafe { heap.alias_view(base + view * PAGE, page * PAGE, PAGE) }, "alias_view page {page}");
            let (handle, off, gpu) = heap.slice(page * PAGE);
            wrap_slice(base + view * PAGE, PAGE, handle, off, gpu);
        };
        // Side by side: pages 0 and 2, then a gap, pages 2 and 3, a gap, and page 1.
        for (view, page) in [(0, 0), (1, 2), (3, 2), (4, 3), (6, 1)] {
            show(view, page);
        }
        let ask = |view: usize, pages: usize| second_address((base + view * PAGE) as u64 + 16, (pages * PAGE) as u64 - 32);
        assert_eq!([ask(0, 1), ask(1, 1), ask(3, 1), ask(3, 2), ask(6, 1)], [0; 5]);
        assert_eq!([ask(0, 2), ask(6, 2), ask(2, 1), ask(1, 2)], [why::UNKNOWN; 4]);
        // Pages 2 and 3 follow each other in the section: their span is no buffer of its own.
        translate((base + 3 * PAGE) as u64, 2 * PAGE as u64).expect("a span of the section");
        assert_eq!(ask(3, 2), 0);
        let before = changed();
        translate(base as u64, 2 * PAGE as u64).expect("a span with a buffer of its own");
        assert_eq!([ask(0, 1), ask(1, 1), ask(0, 2)], [why::TWICE; 3]);
        assert_eq!(ask(6, 1), 0);
        // The other windows are looked after only with the switch.
        let elsewhere = if on() { why::TWICE } else { 0 };
        assert_eq!([ask(3, 1), ask(3, 2)], [elsewhere; 2]);
        assert_eq!(ask(4, 1), 0);
        let made = changed();
        assert!(!on() || made > before);
        // Page 0 is seen at one more place. (Other tests may do the same beside this one, so the count is only a lower bound.)
        show(7, 0);
        assert_eq!(ask(7, 1), elsewhere);
        assert!(!on() || changed() > made);
        // The span goes with one of its pages; page 2 has one address again.
        let made = changed();
        unwrap(base, PAGE);
        assert_eq!([ask(1, 1), ask(3, 1), ask(3, 2), ask(7, 1)], [0; 4]);
        assert!(!on() || changed() > made);
        unwrap(base, 8 * PAGE);
        drop(heap);
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn lazy_backing_wrap_tracks_unmaterialized_and_materialized_state_without_burying_zero() {
        let grave_before = GRAVE.lock().unwrap_or_else(|e| e.into_inner()).len();
        let unmat = Wrap {
            len: LAZY_STEP,
            handle: 0,
            base_offset: 0,
            gpu: 0,
            id: None,
            wrap_id: 9001,
            owned: true,
            touched: AtomicBool::new(false),
            lazy: AtomicBool::new(true),
            backing: Some(Arc::new(LazyBacking::new(0x4000_0000, LAZY_STEP))),
            census_gpu_noted: AtomicBool::new(false),
        };
        assert_eq!(unmat.current_handle(), None);
        assert!(unmat.is_lazy_unresident());
        assert!(!unmat.is_gpu_touched());
        // Burying an unused unmaterialized LazyStep must never enqueue `Gone::Object(0)`.
        bury_wrap(&unmat);
        bury(0);
        collect(0);
        assert_eq!(GRAVE.lock().unwrap_or_else(|e| e.into_inner()).len(), grave_before);

        // Pre-remap deferred materialization sets `handle`/`gpu` while keeping `is_lazy_unresident() == true`.
        // Use a real deferred 4 KiB wrap when the Metal bridge is live so `make_resident` never sees a fake handle.
        let (real_va, real_wrap) = if let Some(metal) = super::super::metal() {
            // SAFETY: standalone 4 KiB test page released at the end of this test.
            let va = unsafe {
                windows_sys::Win32::System::Memory::VirtualAlloc(
                    std::ptr::null(),
                    4096,
                    windows_sys::Win32::System::Memory::MEM_RESERVE
                        | windows_sys::Win32::System::Memory::MEM_COMMIT,
                    windows_sys::Win32::System::Memory::PAGE_READWRITE,
                )
            } as usize;
            let w = metal.wrap_deferred(va as *const u8, 4096).expect("wrap_deferred(4 KiB)");
            (Some((metal, va)), w)
        } else {
            (None, super::super::Wrapped { handle: 0xfeed_beef, gpu: 0x8_4200_0000 })
        };
        let pre_remap = Wrap {
            len: LAZY_STEP,
            handle: 0,
            base_offset: 0,
            gpu: 0,
            id: None,
            wrap_id: 9002,
            owned: true,
            touched: AtomicBool::new(false),
            lazy: AtomicBool::new(true),
            backing: Some(Arc::new(LazyBacking::new_synthetic_for_test(
                0x4200_0000,
                LAZY_STEP,
                Some(real_wrap),
                false,
            ))),
            census_gpu_noted: AtomicBool::new(false),
        };
        assert_eq!(pre_remap.current_handle(), Some(real_wrap.handle));
        assert!(pre_remap.is_lazy_unresident(), "deferred pre-remap buffer is still unresident");
        assert!(!pre_remap.is_gpu_touched());

        let mut m = BTreeMap::new();
        m.insert(0x4200_0000, pre_remap);
        let p = find(&m, 0x4200_1000).expect("resolved synthetic LazyBacking");
        assert_eq!(p.handle, real_wrap.handle);
        assert_eq!(p.gpu, real_wrap.gpu + 0x1000);
        assert_eq!(p.offset, 0x1000);
        let w_after = &m[&0x4200_0000];
        assert!(!w_after.is_lazy_unresident(), "resident after first GPU lookup");
        assert!(w_after.is_gpu_touched());
        if let Some((metal, va)) = real_va {
            metal.release(real_wrap.handle);
            // SAFETY: paired with VirtualAlloc above after handle release.
            unsafe {
                windows_sys::Win32::System::Memory::VirtualFree(
                    va as *mut _,
                    0,
                    windows_sys::Win32::System::Memory::MEM_RELEASE,
                );
            }
        }
    }

    #[test]
    fn single_owned_or_zero_handle_wrap_never_masquerades_as_same_section_in_span_for_root_view() {
        let mut m = BTreeMap::new();
        m.insert(
            0x5000_0000,
            Wrap {
                len: 0x1_0000,
                handle: 0,
                base_offset: 0,
                gpu: 0,
                id: None,
                wrap_id: 9003,
                owned: true,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(true),
                backing: Some(Arc::new(LazyBacking::new(0x5000_0000, 0x1_0000))),
                census_gpu_noted: AtomicBool::new(false),
            },
        );
        // Without a Metal bridge, unmaterialized LazyBacking returns `None` cleanly instead of
        // forging a bogus `same_section` virtual span with `handle == 0` / `gpu == 0`.
        if super::super::metal().is_none() {
            assert_eq!(span_for_root_view(&m, 0x5000_1000, 0x5000_0000, 0x5001_0000, 0x5000_0000), None);
            assert_eq!(span(&m, 0x5000_1000, 0x2000), None);
        }
    }

    #[test]
    fn cold_reap_candidate_policy_rejects_touched_resident_aliased_or_non_step_wraps() {
        let make_wrap = |len: usize, handle: Handle, base_offset: usize, owned: bool, touched: bool, lazy: bool, has_backing: bool| Wrap {
            len,
            handle,
            base_offset,
            gpu: 0x9_0000_0000,
            id: None,
            wrap_id: 77_001,
            owned,
            touched: AtomicBool::new(touched),
            lazy: AtomicBool::new(lazy),
            backing: has_backing.then(|| Arc::new(LazyBacking::new(0x6000_0000, len))),
            census_gpu_noted: AtomicBool::new(false),
        };

        // Untouched, unresident (`lazy`), owned, standalone 32 MiB step -> eligible.
        let clean = make_wrap(LAZY_STEP, 0xABCD, 0, true, false, true, false);
        assert!(is_cold_reap_candidate(&clean, false, false, false, false));

        // Any violation disqualifies reaping.
        assert!(!is_cold_reap_candidate(&clean, true, false, false, false), "resident_by_pages");
        assert!(!is_cold_reap_candidate(&clean, false, true, false, false), "pinned");
        assert!(!is_cold_reap_candidate(&clean, false, false, true, false), "overlapping span");
        assert!(!is_cold_reap_candidate(&clean, false, false, false, true), "previously probe-rejected");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 0, true, true, true, false), false, false, false, false), "touched");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 0, true, false, false, false), false, false, false, false), "not lazy");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 0, false, false, true, false), false, false, false, false), "not owned (section slice)");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 4096, true, false, true, false), false, false, false, false), "non-zero base_offset");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP / 2, 0xABCD, 0, true, false, true, false), false, false, false, false), "non-32-MiB step");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0, 0, true, false, true, false), false, false, false, false), "zero handle");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 0, true, false, true, true), false, false, false, false), "already LazyBacking");
    }

    #[test]
    fn cold_reap_transitions_unexposed_step_to_lazy_backing_and_preserves_exposed_step() {
        // Use high synthetic title VAs disjoint from other tests in `pages::OWNERS`.
        let at_cold = 0x79_0000_0000usize;
        let at_race = 0x79_0400_0000usize;
        let old_handle_cold = 0xCAFE_0001u64;
        let old_handle_race = 0xCAFE_0002u64;

        let id_cold = super::super::pages::added(at_cold as u64, LAZY_STEP as u64, 0xA_0000_0000, Some(old_handle_cold));
        let id_race = super::super::pages::added(at_race as u64, LAZY_STEP as u64, 0xA_0400_0000, Some(old_handle_race));
        let mut m = BTreeMap::new();
        m.insert(
            at_cold,
            Wrap {
                len: LAZY_STEP,
                handle: old_handle_cold,
                base_offset: 0,
                gpu: 0xA_0000_0000,
                id: id_cold,
                wrap_id: 88_001,
                owned: true,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(true),
                backing: None,
                census_gpu_noted: AtomicBool::new(false),
            },
        );
        m.insert(
            at_race,
            Wrap {
                len: LAZY_STEP,
                handle: old_handle_race,
                base_offset: 0,
                gpu: 0xA_0400_0000,
                id: id_race,
                wrap_id: 88_002,
                owned: true,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(true),
                backing: None,
                census_gpu_noted: AtomicBool::new(false),
            },
        );

        // 1. Stale `wrap_id` or `handle` is safely skipped without mutating the map.
        assert_eq!(
            transition_cold_step_in_map(&mut m, at_cold, old_handle_cold, 99_999, false, false, false),
            ColdReapOutcome::Skipped
        );

        // 2. Unexposed cold step transitions cleanly to `LazyBacking` (`from_cold_reap = true`,
        //    `handle = 0`, `gpu = 0`, `lazy = true`) and returns `old_handle_cold` for burial.
        assert_eq!(
            transition_cold_step_in_map(&mut m, at_cold, old_handle_cold, 88_001, false, false, false),
            ColdReapOutcome::Reaped { old_handle: old_handle_cold }
        );
        let reaped = m.get(&at_cold).expect("reaped wrap remains tracked in WRAPS");
        assert_eq!(reaped.handle, 0);
        assert_eq!(reaped.gpu, 0);
        assert!(reaped.is_lazy_unresident());
        assert!(!reaped.is_gpu_touched());
        assert_eq!(reaped.current_handle(), None);
        assert!(reaped.backing.as_ref().is_some_and(|b| b.is_from_cold_reap()));
        assert_eq!(reaped.id, id_cold, "page-table id preserved in-place with zero ID churn");

        // 3. Simulate the 1-in-a-million race where `pages::name_buffer` exposes a page of `at_race`
        //    right before `transition_cold_step_in_map` runs: must leave `pages::OWNERS` and `id_race`
        //    100% untouched (zero live GPU zero-window) and NOT reap!
        super::super::pages::name_buffer(at_race as u64, 1 << 16);
        let race_outcome = transition_cold_step_in_map(&mut m, at_race, old_handle_race, 88_002, false, false, false);
        assert_eq!(race_outcome, ColdReapOutcome::RestoredExposed);
        let kept = m.get(&at_race).expect("raced wrap stays live");
        assert_eq!(kept.handle, old_handle_race);
        assert_eq!(kept.id, id_race, "exposed wrap keeps original page-table id untouched");
        assert!(!kept.is_lazy_unresident(), "raced wrap marked non-lazy");
        assert!(kept.backing.is_none());

        // Clean up synthetic `pages::OWNERS` entries so other tests see clean state.
        super::super::pages::buffer_released(at_race as u64, 1 << 16);
        if let Some(w) = m.remove(&at_cold)
            && let Some(id) = w.id
        {
            let (live, _) = super::super::pages::unmap(id, at_cold as u64, LAZY_STEP as u64, |_, _| None);
            if live {
                super::super::pages::free_ids(&[id]);
            }
        }
        if let Some(w) = m.remove(&at_race)
            && let Some(id) = w.id
        {
            let (live, _) = super::super::pages::unmap(id, at_race as u64, LAZY_STEP as u64, |_, _| None);
            if live {
                super::super::pages::free_ids(&[id]);
            }
        }
        if let Some(set) = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            set.remove(&old_handle_race);
        }
    }

    #[test]
    fn cold_reap_boot_window_and_empty_streak_auto_stop_permanently() {
        // Window & cadence checks.
        assert!(!should_run_cold_reap(1470, false), "before start frame");
        assert!(!should_run_cold_reap(1501, false), "off cadence");
        assert!(should_run_cold_reap(1500, false), "at start frame");
        assert!(should_run_cold_reap(2370, false), "old v4.9 last tick (2370) is now well inside the window");
        assert!(should_run_cold_reap(2400, false), "old v4.9 hard cap (2400) no longer stops reaping");
        assert!(should_run_cold_reap(3480, false), "late boot tick inside the widened window");
        assert!(should_run_cold_reap(3570, false), "last cadence tick inside window");
        assert!(!should_run_cold_reap(3600, false), "hard cap at END_FRAME");
        assert!(!should_run_cold_reap(3630, false), "never runs past END_FRAME");
        assert!(!should_run_cold_reap(5400, false), "never runs during late driving");
        assert!(!should_run_cold_reap(1530, true), "auto-stopped latch suppresses all further sweeps");

        // 10 consecutive empty sweeps latch `done = true`, while any non-empty sweep resets streak.
        let streak = AtomicU64::new(0);
        let done = AtomicBool::new(false);
        assert!(!finish_cold_reap_sweep(8, 1500, &streak, &done));
        assert!(!done.load(Ordering::Acquire));
        assert!(!finish_cold_reap_sweep(0, 1530, &streak, &done));
        assert_eq!(streak.load(Ordering::Relaxed), 1);
        assert!(!finish_cold_reap_sweep(4, 1560, &streak, &done), "non-empty sweep resets streak");
        assert_eq!(streak.load(Ordering::Relaxed), 0);
        let mut frame = 1590;
        for i in 1..COLD_REAP_MAX_EMPTY_STREAK {
            assert!(!finish_cold_reap_sweep(0, frame, &streak, &done), "empty sweep {i} of 10 must not auto-stop");
            assert_eq!(streak.load(Ordering::Relaxed), i);
            assert!(!done.load(Ordering::Acquire));
            frame += COLD_REAP_CADENCE_FRAMES;
        }
        assert_eq!(streak.load(Ordering::Relaxed), 9, "9 consecutive empty sweeps: still reaping");
        assert!(finish_cold_reap_sweep(0, frame, &streak, &done), "10th consecutive empty sweep auto-stops");
        assert!(done.load(Ordering::Acquire));

        // A non-empty sweep after 9 empties resets the streak (no premature stop).
        let streak3 = AtomicU64::new(0);
        let done3 = AtomicBool::new(false);
        for k in 0..9u64 {
            assert!(!finish_cold_reap_sweep(0, 1500 + k * COLD_REAP_CADENCE_FRAMES, &streak3, &done3));
        }
        assert!(!finish_cold_reap_sweep(2, 1770, &streak3, &done3));
        assert_eq!(streak3.load(Ordering::Relaxed), 0);
        assert!(!done3.load(Ordering::Acquire));

        // Final cadence tick (`3570`) latches `done = true` even when `batch_steps > 0`; `3540` does not.
        let streak2 = AtomicU64::new(0);
        let done2 = AtomicBool::new(false);
        assert!(!finish_cold_reap_sweep(8, 3540, &streak2, &done2));
        assert!(!done2.load(Ordering::Acquire));
        assert!(finish_cold_reap_sweep(8, 3570, &streak2, &done2));
        assert!(done2.load(Ordering::Acquire));
    }

    #[test]
    fn pin_handle_hasher_mixes_high_bits() {
        // PinHandleHasher mixes high bits into low bits.
        use std::hash::Hasher;
        let mut h1 = PinHandleHasher::default();
        h1.write_u64(0x0000_0001_0000_0010);
        let mut h2 = PinHandleHasher::default();
        h2.write_u64(0x0000_0002_0000_0010);
        assert_ne!(h1.finish(), h2.finish());
    }
}
